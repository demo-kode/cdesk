# Building local dictation

Use CMake 3.20 or newer and a C++17 compiler. The build fetches a pinned [whisper.cpp](https://github.com/ggml-org/whisper.cpp) release, verifies its archive hash and links its CPU backend and bundled miniaudio capture code. For an offline build pass `-DFETCHCONTENT_SOURCE_DIR_WHISPER_CPP=/path/to/whisper.cpp-1.9.6` to the configure step.

From the repository root run

```sh
cmake -S voice -B target/voice -DCMAKE_BUILD_TYPE=Release
cmake --build target/voice --config Release --target cdesk-voice --parallel
```

Place the executable from `target/voice` (Visual Studio uses `target/voice/Release`) alongside the cdesk binary before running the installer. For distribution include the whisper.cpp license and miniaudio notice from the dependency source. The app supports a keyboard-only build without the helper.

The helper reads `record` and `stop` on standard input and reports microphone levels and UTF-8 results on standard output. It reads `ggml-small.bin` from its working directory. For a microphone-free test, run the helper with `--pcm` and pipe mono 16 kHz signed 16-bit little-endian audio into standard input. A successful response begins with `text fr` or `text en`. Silence returns an error without inserting text.
