// Benchmark only. Links the same already-built whisper.cpp libraries as Voicer.
#include "whisper.h"
#include "ggml-backend.h"
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <fstream>
#include <iostream>
#include <iterator>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

struct Clip { std::string id, language; std::vector<float> audio; };
struct Variant { const char *name; bool text_only, no_fallback; };
static const Variant variants[] = {
    {"baseline", false, false}, {"text_only", true, false},
    {"no_fallback", false, true}, {"both", true, true},
};

static std::vector<float> wav(const std::string &path) {
    std::ifstream f(path, std::ios::binary);
    std::vector<unsigned char> b((std::istreambuf_iterator<char>(f)), {});
    auto u16 = [&](size_t i) { return uint16_t(b.at(i)) | (uint16_t(b.at(i+1)) << 8); };
    auto u32 = [&](size_t i) { return uint32_t(u16(i)) | (uint32_t(u16(i+2)) << 16); };
    if (b.size() < 44 || std::memcmp(b.data(), "RIFF", 4) || std::memcmp(b.data()+8, "WAVE", 4)) throw std::runtime_error("Not WAV");
    bool valid = false;
    for (size_t i = 12; i + 8 <= b.size();) {
        size_t size = u32(i+4), data = i+8;
        if (data + size > b.size()) throw std::runtime_error("Truncated WAV");
        if (!std::memcmp(b.data()+i, "fmt ", 4)) valid = size >= 16 && u16(data)==1 && u16(data+2)==1 && u32(data+4)==16000 && u16(data+14)==16;
        if (!std::memcmp(b.data()+i, "data", 4)) {
            if (!valid) throw std::runtime_error("Need mono 16-bit PCM, 16 kHz");
            std::vector<float> out;
            for (size_t n = data; n + 1 < data+size; n += 2) out.push_back(int16_t(u16(n)) / 32768.0f);
            return out;
        }
        i = data + size + (size % 2);
    }
    throw std::runtime_error("No audio data");
}

static whisper_full_params params(const char *language, const Variant &v, const char *vad) {
    auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.n_threads = 8;
    p.greedy.best_of = 1;
    p.no_context = true;
    p.suppress_nst = true;
    p.print_progress = p.print_realtime = p.print_special = p.print_timestamps = false;
    p.language = language;
    p.no_timestamps = v.text_only;
    if (v.no_fallback) p.temperature_inc = 0.0f;
    p.vad = vad != nullptr;
    p.vad_model_path = vad;
    return p;
}

int main(int argc, char **argv) {
    if (argc != 6) { std::cerr << "bench MODEL VAD MANIFEST_TSV REPEATS OUTPUT_TSV\n"; return 2; }
    std::ifstream manifest(argv[3]);
    std::vector<Clip> clips;
    for (std::string line; std::getline(manifest, line);) {
        std::istringstream row(line); std::string id, lang, path;
        std::getline(row, id, '\t'); std::getline(row, lang, '\t'); std::getline(row, path);
        clips.push_back({id, lang, wav(path)});
    }
    if (clips.empty()) throw std::runtime_error("No clips");
    auto cp = whisper_context_default_params(); cp.use_gpu = true; cp.flash_attn = true;
    auto *ctx = whisper_init_from_file_with_params(argv[1], cp);
    if (!ctx) return 3;
    bool gpu = false;
    for (size_t i = 0; i < ggml_backend_dev_count(); ++i) {
        auto type = ggml_backend_dev_type(ggml_backend_dev_get(i));
        gpu |= type == GGML_BACKEND_DEVICE_TYPE_GPU || type == GGML_BACKEND_DEVICE_TYPE_IGPU;
    }
    if (!gpu) { std::cerr << "Benchmark requires a visible GPU; refusing CPU fallback.\n"; whisper_free(ctx); return 7; }
    // Match Voicer's main-state warm-up, then warm the VAD and each experimental mode too.
    std::vector<float> silence(16000, 0.0f);
    if (whisper_full(ctx, params("en", variants[0], nullptr), silence.data(), silence.size())) return 4;
    for (const auto &v : variants) {
        if (whisper_full(ctx, params("en", v, argv[2]), clips[0].audio.data(), clips[0].audio.size())) return 5;
    }
    std::cerr << "PROFILE warmup\n"; whisper_print_timings(ctx); std::cerr << "END_PROFILE\n";
    std::ofstream out(argv[5]);
    out << "run\tclip\tvariant\trepeat\taudio_seconds\twall_ms\ttext\n";
    int run = 0, repeats = std::stoi(argv[4]);
    // Rotate clips between rounds. Variant order differs across clips, with each variant
    // appearing equally often in each position across the eight-clip corpus.
    for (int round = 0; round < repeats; ++round) {
        for (size_t index = 0; index < clips.size(); ++index) {
            const auto &clip = clips[(index + round) % clips.size()];
            for (int position = 0; position < 4; ++position) {
                const auto &v = variants[(position + index + round) % 4];
                whisper_reset_timings(ctx);
                auto p = params(clip.language.c_str(), v, argv[2]);
                auto start = std::chrono::steady_clock::now();
                int status = whisper_full(ctx, p, clip.audio.data(), clip.audio.size());
                double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - start).count();
                if (status) { std::cerr << "Failure " << status << "\n"; return 6; }
                std::string text;
                for (int s = 0; s < whisper_full_n_segments(ctx); ++s) { text += whisper_full_get_segment_text(ctx,s); text += ' '; }
                for (char &ch : text) if (ch=='\t' || ch=='\n' || ch=='\r') ch=' ';
                out << run << '\t' << clip.id << '\t' << v.name << '\t' << round << '\t' << clip.audio.size()/16000.0 << '\t' << ms << '\t' << text << '\n';
                out.flush();
                std::cerr << "PROFILE " << run << "\n"; whisper_print_timings(ctx); std::cerr << "END_PROFILE\n";
                std::cout << ++run << '/' << repeats * clips.size() * 4 << ' ' << clip.id << ' ' << v.name << ' ' << ms << "ms\n" << std::flush;
            }
        }
    }
    whisper_free(ctx);
}
