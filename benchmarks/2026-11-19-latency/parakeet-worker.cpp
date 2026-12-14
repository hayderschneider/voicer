#include "common.h"
#include "transcribe.h"

static void check(transcribe_status status) {
    if (status != TRANSCRIBE_OK) throw std::runtime_error("transcribe status " + std::to_string(status));
}
int main(int argc, char **argv) {
    try {
        if (argc != 4) throw std::runtime_error("parakeet-worker MODEL vulkan|cpu WARMUP_WAV");
        std::string backend = argv[2];
        if (backend != "cpu" && backend != "vulkan") throw std::runtime_error("Invalid backend");
        auto start = Clock::now();
        check(transcribe_init_backends_default());
        transcribe_model_load_params lp;
        transcribe_model_load_params_init(&lp);
        lp.backend = backend == "cpu" ? TRANSCRIBE_BACKEND_CPU : TRANSCRIBE_BACKEND_VULKAN;
        transcribe_model *model = nullptr;
        check(transcribe_model_load_file(argv[1], &lp, &model));
        const char *actual = transcribe_model_backend(model);
        std::cerr << "ACTUAL_BACKEND " << (actual ? actual : "unknown") << '\n';
        std::string actual_name = actual ? actual : "";
        std::transform(actual_name.begin(), actual_name.end(), actual_name.begin(),
                       [](unsigned char c) { return c >= 'A' && c <= 'Z' ? c + ('a' - 'A') : c; });
        if (backend == "vulkan" && actual_name.rfind("vulkan", 0) != 0)
            throw std::runtime_error("Refusing GPU fallback");
        transcribe_session_params sp;
        transcribe_session_params_init(&sp); sp.n_threads = 8;
        transcribe_session *session = nullptr;
        check(transcribe_session_init(model, &sp, &session));
        double load_ms = elapsed_ms(start);
        transcribe_run_params rp;
        transcribe_run_params_init(&rp);
        rp.timestamps = TRANSCRIBE_TIMESTAMPS_NONE;
        // Parakeet detects language itself; it does not accept language hints.
        start = Clock::now();
        auto warm = read_wav(argv[3]);
        for (int i = 0; i < 2; ++i) check(transcribe_run(session, warm.data(), warm.size(), &rp));
        std::cout << "{\"ready\":true,\"backend\":" << json_string(actual)
                  << ",\"load_ms\":" << load_ms << ",\"warmup_ms\":" << elapsed_ms(start) << "}" << std::endl;
        Request r;
        while (request(r)) {
            auto audio = audio_for(r);
            transcribe_reset_timings(session);
            start = Clock::now();
            check(transcribe_run(session, audio.data(), audio.size(), &rp));
            double wall = elapsed_ms(start);
            transcribe_timings t;
            transcribe_timings_init(&t); check(transcribe_get_timings(session, &t));
            std::cout << "{\"id\":" << json_string(r.id) << ",\"wall_ms\":" << wall
                      << ",\"mel_ms\":" << t.mel_ms << ",\"encode_ms\":" << t.encode_ms
                      << ",\"decode_ms\":" << t.decode_ms
                      << ",\"text\":" << json_string(transcribe_full_text(session)) << "}" << std::endl;
        }
        transcribe_session_free(session); transcribe_model_free(model);
    } catch (const std::exception &e) { std::cerr << e.what() << '\n'; return 1; }
}
