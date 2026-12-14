#pragma once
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

using Clock = std::chrono::steady_clock;
inline double elapsed_ms(Clock::time_point start) {
    return std::chrono::duration<double, std::milli>(Clock::now() - start).count();
}
inline std::string json_string(const std::string &s) {
    std::string out = "\"";
    const char *hex = "0123456789abcdef";
    for (unsigned char c : s) {
        if (c == '\\' || c == '"') { out += '\\'; out += c; }
        else if (c < 32) { out += "\\u00"; out += hex[c >> 4]; out += hex[c & 15]; }
        else out += c;
    }
    return out + '"';
}
inline std::vector<float> read_wav(const std::string &path) {
    std::ifstream f(path, std::ios::binary);
    std::vector<unsigned char> b((std::istreambuf_iterator<char>(f)), {});
    auto u16 = [&](size_t i) { return uint16_t(b.at(i)) | (uint16_t(b.at(i + 1)) << 8); };
    auto u32 = [&](size_t i) { return uint32_t(u16(i)) | (uint32_t(u16(i + 2)) << 16); };
    if (b.size() < 44 || std::memcmp(b.data(), "RIFF", 4) || std::memcmp(b.data() + 8, "WAVE", 4))
        throw std::runtime_error("Not WAV: " + path);
    bool valid = false;
    for (size_t i = 12; i + 8 <= b.size();) {
        size_t size = u32(i + 4), data = i + 8;
        if (size > b.size() - data) throw std::runtime_error("Truncated WAV");
        if (!std::memcmp(b.data() + i, "fmt ", 4))
            valid = size >= 16 && u16(data) == 1 && u16(data + 2) == 1 && u32(data + 4) == 16000 && u16(data + 14) == 16;
        if (!std::memcmp(b.data() + i, "data", 4)) {
            if (!valid || size % 2) throw std::runtime_error("Need mono 16-bit PCM, 16 kHz");
            std::vector<float> out;
            for (size_t n = data; n + 1 < data + size; n += 2) out.push_back(int16_t(u16(n)) / 32768.0f);
            return out;
        }
        i = data + size + size % 2;
    }
    throw std::runtime_error("No audio data");
}

// Requests are ID<TAB>LANGUAGE<TAB>WAV<TAB>START_SAMPLE<TAB>END_SAMPLE.
// Keeping a worker resident excludes loading/warmup and permits real-time replay.
struct Request { std::string id, language, path; size_t begin, end; };
inline bool request(Request &r) {
    std::string line, begin, end;
    if (!std::getline(std::cin, line)) return false;
    std::istringstream row(line);
    if (!std::getline(row, r.id, '\t') || !std::getline(row, r.language, '\t') ||
        !std::getline(row, r.path, '\t') || !std::getline(row, begin, '\t') || !std::getline(row, end))
        throw std::runtime_error("Invalid request");
    r.begin = std::stoull(begin); r.end = std::stoull(end);
    return true;
}
inline std::vector<float> audio_for(const Request &r) {
    auto audio = read_wav(r.path);
    size_t end = r.end ? r.end : audio.size();
    if (r.begin >= end || end > audio.size()) throw std::runtime_error("Invalid sample range");
    return {audio.begin() + r.begin, audio.begin() + end};
}
