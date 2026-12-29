// Private stdin/stdout pipes from the desktop daemon. Each request is a byte
// count followed by mono 16 kHz PCM16. EOF releases the Metal/model context.
// Usage: talk-decoder MODEL [LANGUAGE]. Without a language each request detects its own.
#include "whisper.h"
#include "json.hpp"
#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <memory>
#include <poll.h>
#include <unistd.h>
#include <vector>

int main(int argc, char **argv) {
    if (argc < 2 || argc > 3) return 1;
    const char *language = argc == 3 ? argv[2] : "auto";
    if (argc == 3 && whisper_lang_id(language) < 0) return 1;
    // ggml otherwise wakes a Metal residency thread every 5 ms between requests.
    setenv("GGML_METAL_NO_RESIDENCY", "1", 1);
    std::unique_ptr<whisper_context, decltype(&whisper_free)> ctx(
        whisper_init_from_file_with_params(argv[1], whisper_context_default_params()), whisper_free);
    if (!ctx) return 1;
    auto params = whisper_full_default_params(WHISPER_SAMPLING_BEAM_SEARCH);
    params.language = language;
    params.no_context = true;
    params.print_progress = params.print_realtime = params.print_timestamps = false;
    params.n_threads = 2;
    std::cout << "ready" << std::endl;
    uint32_t bytes;
    for (;;) {
        // Release the model after an inactive minute or when the daemon closes
        // its pipe. The next utterance transparently starts a fresh worker.
        pollfd input{STDIN_FILENO, POLLIN, 0};
        if (poll(&input, 1, 60000) <= 0 || !std::cin.read(reinterpret_cast<char *>(&bytes), sizeof(bytes))) break;
        if (!bytes || bytes % 2 || bytes > 16000 * 16 * 2) return 1;
        std::vector<int16_t> pcm(bytes / 2);
        if (!std::cin.read(reinterpret_cast<char *>(pcm.data()), bytes)) return 1;
        std::vector<float> samples(pcm.begin(), pcm.end());
        for (float &value : samples) value /= 32768.0f;
        if (whisper_full(ctx.get(), params, samples.data(), static_cast<int>(samples.size())) != 0) return 1;
        std::string text;
        auto segments = nlohmann::json::array();
        for (int i = 0; i < whisper_full_n_segments(ctx.get()); ++i) {
            std::string segment = whisper_full_get_segment_text(ctx.get(), i);
            const auto start = segment.find_first_not_of(" \t\r\n");
            const auto end = segment.find_last_not_of(" \t\r\n");
            if (start == std::string::npos || (segment[start] == '[' && segment[end] == ']')) continue;
            if (!text.empty()) text += ' ';
            segment = segment.substr(start, end - start + 1);
            text += segment;
            const int64_t from = whisper_full_get_segment_t0(ctx.get(), i) * 10;
            const int64_t to = std::min<int64_t>(whisper_full_get_segment_t1(ctx.get(), i) * 10, samples.size() / 16);
            if (from >= 0 && to > from) segments.push_back({{"text", segment}, {"startMs", from}, {"endMs", to}});
        }
        std::cout << nlohmann::json({{"text", text}, {"segments", std::move(segments)},
            {"language", whisper_lang_str(whisper_full_lang_id(ctx.get()))}})
            .dump(-1, ' ', false, nlohmann::json::error_handler_t::replace) << std::endl;
    }
    return 0;
}
