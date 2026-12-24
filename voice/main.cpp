// Local helper. stdin controls a recording, stdout carries levels and
// single-line results. The mic is closed before decoding or waiting idle.
#define NOMINMAX
#include "audio.h"
#include "whisper.h"
#include <algorithm>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <future>
#include <iostream>
#include <memory>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using namespace std::chrono_literals;
constexpr size_t rate = WHISPER_SAMPLE_RATE;
constexpr size_t limit = 120 * rate;

struct Audio {
    std::vector<float> samples = std::vector<float>(limit);
    std::atomic<size_t> written{0};
};

// No locks, allocation or I/O on the audio callback thread.
static void capture(ma_device *device, void *, const void *input, ma_uint32 frames) {
    auto &a = *static_cast<Audio *>(device->pUserData);
    const size_t pos = a.written.load(std::memory_order_relaxed);
    const size_t n = std::min<size_t>(frames, limit - pos);
    if (input && n) {
        std::copy_n(static_cast<const float *>(input), n, a.samples.data() + pos);
        a.written.store(pos + n, std::memory_order_release);
    }
}

static float peak(const float *data, size_t n) {
    float v = 0;
    for (size_t i = 0; i < n; ++i) v = std::max(v, std::abs(data[i]));
    return v;
}

static bool record(Audio &a) {
    ma_device_config cfg = ma_device_config_init(ma_device_type_capture);
    cfg.capture.format = ma_format_f32;
    cfg.capture.channels = 1;
    cfg.sampleRate = rate;
    cfg.dataCallback = capture;
    cfg.pUserData = &a;
    ma_device dev;
    if (ma_device_init(nullptr, &cfg, &dev) != MA_SUCCESS)
        throw std::runtime_error("Check the default microphone and microphone permissions.");
    std::unique_ptr<ma_device, decltype(&ma_device_uninit)> guard(&dev, ma_device_uninit);
    if (ma_device_start(&dev) != MA_SUCCESS)
        throw std::runtime_error("Cannot start the default microphone.");
    std::cout << "recording" << std::endl;
    auto stop = std::async(std::launch::async, [] {
        std::string command;
        return std::getline(std::cin, command) && command == "stop";
    });
    size_t pos = 0;
    while (stop.wait_for(80ms) != std::future_status::ready) {
        const size_t end = a.written.load(std::memory_order_acquire);
        if (end == limit) {
            std::cout << "limit" << std::endl;
            break;
        }
        const float level = peak(a.samples.data() + pos, end - pos);
        std::cout << "level " << std::min(8, int(std::sqrt(level) * 15)) << std::endl;
        pos = end;
    }
    guard.reset();
    if (!stop.get()) return false;
    a.samples.resize(a.written.load());
    return true;
}

using Model = std::unique_ptr<whisper_context, decltype(&whisper_free)>;

static void transcribe(Model &model, const std::vector<float> &audio) {
    if (audio.size() < rate / 4 || peak(audio.data(), audio.size()) < 0.004f)
        throw std::runtime_error("No speech detected. Try again.");
    if (!model) {
        auto config = whisper_context_default_params();
        config.use_gpu = false;
        model.reset(whisper_init_from_file_with_params("ggml-small.bin", config));
        if (!model || !whisper_is_multilingual(model.get()))
            throw std::runtime_error("Cannot load multilingual Whisper Small.");
    }
    auto *ctx = model.get();
    const int threads = std::clamp(std::thread::hardware_concurrency() / 2, 1u, 6u);
    std::vector<float> probabilities(whisper_lang_max_id() + 1);
    if (whisper_pcm_to_mel(ctx, audio.data(), int(std::min(audio.size(), 30 * rate)), threads) ||
        whisper_lang_auto_detect(ctx, 0, threads, probabilities.data()) < 0)
        throw std::runtime_error("Language detection failed.");
    const bool french = probabilities[whisper_lang_id("fr")] > probabilities[whisper_lang_id("en")];
    auto params = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    params.n_threads = threads;
    params.language = french ? "fr" : "en";
    params.translate = false;
    params.no_context = true;
    params.print_progress = params.print_realtime = params.print_timestamps = false;
    params.greedy.best_of = 1;
    params.temperature_inc = 0;
    params.suppress_nst = true;
    if (whisper_full(ctx, params, audio.data(), int(audio.size())))
        throw std::runtime_error("Whisper could not transcribe this recording.");
    std::string text;
    for (int i = 0; i < whisper_full_n_segments(ctx); ++i) {
        if (whisper_full_get_segment_no_speech_prob(ctx, i) > 0.8f) continue;
        text += whisper_full_get_segment_text(ctx, i);
    }
    for (char &c : text) if (c == '\r' || c == '\n') c = ' ';
    if (text.find_first_not_of(" \t") == std::string::npos)
        throw std::runtime_error("No speech detected. Try again.");
    std::cout << "text " << params.language << ' ' << text << std::endl;
}

int main(int argc, char **argv) {
    Model model(nullptr, whisper_free);
    try {
        // Smoke-test decoding with 16 kHz mono signed PCM, without opening a mic.
        if (argc == 2 && std::string(argv[1]) == "--pcm") {
#ifdef _WIN32
            _setmode(_fileno(stdin), _O_BINARY);
#endif
            std::vector<int16_t> pcm(limit);
            std::cin.read(reinterpret_cast<char *>(pcm.data()), pcm.size() * sizeof(int16_t));
            std::vector<float> audio(size_t(std::cin.gcount()) / sizeof(int16_t));
            for (size_t i = 0; i < audio.size(); ++i) audio[i] = pcm[i] / 32768.f;
            transcribe(model, audio);
            return 0;
        }
        std::string command;
        while (std::getline(std::cin, command) && command == "record") {
            Audio audio;
            if (!record(audio)) break;
            transcribe(model, audio.samples);
        }
    } catch (const std::exception &e) {
        std::cout << "error " << e.what() << std::endl;
        return 1;
    }
    return 0;
}
