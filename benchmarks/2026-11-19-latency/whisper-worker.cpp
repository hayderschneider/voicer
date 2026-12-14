#include "common.h"
#include "whisper.h"
#include "ggml-backend.h"

int main(int argc, char **argv) {
    try {
        if (argc != 4) throw std::runtime_error("whisper-worker MODEL VAD WARMUP_WAV");
        auto start = Clock::now();
        auto cp = whisper_context_default_params();
        cp.use_gpu = true; cp.flash_attn = true;
        auto *ctx = whisper_init_from_file_with_params(argv[1], cp);
        if (!ctx) throw std::runtime_error("Model load failed");
        bool gpu = false;
        for (size_t i = 0; i < ggml_backend_dev_count(); ++i) {
            auto dev = ggml_backend_dev_get(i);
            auto type = ggml_backend_dev_type(dev);
            if (type == GGML_BACKEND_DEVICE_TYPE_GPU || type == GGML_BACKEND_DEVICE_TYPE_IGPU) {
                gpu = true;
                std::cerr << "GPU_DEVICE " << ggml_backend_dev_name(dev) << ' ' << ggml_backend_dev_description(dev) << '\n';
            }
        }
        if (!gpu) throw std::runtime_error("No GPU visible; refusing CPU fallback");
        double load_ms = elapsed_ms(start);
        auto params = [&](const char *language) {
            auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
            p.n_threads = 8; p.greedy.best_of = 1;
            p.no_context = true; p.suppress_nst = true;
            p.print_progress = p.print_realtime = p.print_special = p.print_timestamps = false;
            p.language = language;
            p.vad = std::string(argv[2]) != "none";
            p.vad_model_path = p.vad ? argv[2] : nullptr;
            return p;
        };
        start = Clock::now();
        auto warm = read_wav(argv[3]);
        for (int i = 0; i < 2; ++i)
            if (whisper_full(ctx, params("en"), warm.data(), warm.size())) throw std::runtime_error("Warmup failed");
        std::cout << "{\"ready\":true,\"load_ms\":" << load_ms << ",\"warmup_ms\":" << elapsed_ms(start) << "}" << std::endl;
        Request r;
        while (request(r)) {
            auto audio = audio_for(r);
            whisper_reset_timings(ctx);
            start = Clock::now();
            int status = whisper_full(ctx, params(r.language.c_str()), audio.data(), audio.size());
            double wall = elapsed_ms(start);
            if (status) throw std::runtime_error("Recognition failed: " + std::to_string(status));
            std::string text;
            for (int i = 0; i < whisper_full_n_segments(ctx); ++i) { text += whisper_full_get_segment_text(ctx, i); text += ' '; }
            // This API returns allocated timings averaged per encoder/decoder
            // invocation, not the total stage cost of this recognition call.
            auto *t = whisper_get_timings(ctx);
            std::cout << "{\"id\":" << json_string(r.id) << ",\"wall_ms\":" << wall
                      << ",\"encode_ms\":" << t->encode_ms << ",\"decode_ms\":" << t->decode_ms
                      << ",\"text\":" << json_string(text) << "}" << std::endl;
            delete t;
        }
        whisper_free(ctx);
    } catch (const std::exception &e) { std::cerr << e.what() << '\n'; return 1; }
}
