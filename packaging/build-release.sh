#!/usr/bin/env bash
# Called from a freshly extracted offline source bundle on Ubuntu.
set -euo pipefail
out=$1
target=x86_64-unknown-linux-musl
export CC_x86_64_unknown_linux_musl=musl-gcc
export RUSTFLAGS="--remap-path-prefix=$HOME=/builder"
cargo build --release --bin cdesk --target "$target" --frozen
app="target/$target/release/cdesk"
"$app" --version

# Link against the oldest libc in the release test matrix. Keep Cargo and
# the checkout outside the container. No CMake downloads during this build.
mkdir -p target/voice
docker run --rm -v "$PWD/voice:/source:ro" -v "$(realpath ../whisper):/whisper:ro" \
    -v "$PWD/target/voice:/out" debian:bookworm-slim bash -euc '
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends cmake g++ make
    cmake -S /source -B /tmp/build -DCMAKE_BUILD_TYPE=Release \
        -DFETCHCONTENT_SOURCE_DIR_WHISPER_CPP=/whisper \
        -DFETCHCONTENT_FULLY_DISCONNECTED=ON \
        -DCMAKE_EXE_LINKER_FLAGS="-static-libgcc -static-libstdc++"
    cmake --build /tmp/build --config Release --target cdesk-voice --parallel 2
    strip -o /out/cdesk-voice /tmp/build/cdesk-voice
    ldd /out/cdesk-voice
'
python packaging/build.py deb --app "$app" --voice target/voice/cdesk-voice --out "$out"
python scripts/check_release.py "$out"/*.deb
