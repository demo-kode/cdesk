# Building and releasing cdesk

## Run a release

1. Set the next version in `Cargo.toml`. Update the `cdesk` entry in `Cargo.lock` with Cargo. Use `X.Y.Z-alpha.N` for an alpha or `X.Y.Z` for a stable release. Merge to the default branch once **Checks** passes.
2. In **Actions**, select **Build cdesk release** and click **Run workflow**. Select the default branch. Leave the draft option unchecked for a rehearsal. Check it to prepare an unpublished GitHub release.
3. Download `cdesk-<version>` from the run. It contains the MSI, the Debian package, the source archive and `SHA256SUMS`. The smaller `part-*` artifacts are intermediate files. Verify the extracted bundle with `sha256sum -c SHA256SUMS` on Linux or `Get-FileHash` on Windows.
4. For a draft, open **Releases**. Check the target commit, four assets, prerelease flag and links. Add a short changelog, then choose **Publish release** when ready. The workflow never publishes. APT signing and Pages deployment run separately after publication.

The equivalent commands from a checkout connected to GitHub are

~~~sh
gh workflow run release.yml --ref main
gh workflow run release.yml --ref main -f draft=true
~~~

Choose one command per run. The first creates build artifacts only. The second also creates a draft. Alpha versions are marked as prereleases. An existing tag or release blocks creation of another draft. If an upload failed partway through, inspect the draft and remove it only after confirming it is safe to discard. Use a new version for any published changes.

### What runs

- Pushes to `main` and pull requests run the Rust tests, formatting, Clippy, packaging tests, license inventory and Linux setup checks. The release workflow repeats these checks at the selected commit.
- Both platforms build from the same source archive using the Rust version in `packaging/rust-version` and the locked, vendored dependencies. The Linux app targets musl. Its voice helper builds in Debian 12. Windows uses MSVC and WiX.
- Separate Windows, Ubuntu and Debian jobs install and remove the packages. They run terminal tests for worktrees, PrePR, local submission and reopening. The hosted jobs use offline provider fixtures. Windows and Ubuntu also check that both signed-out provider CLIs offer sign-in.
- The final bundle is available for 14 days. A draft can run only on the default branch. Only that job requests write access to repository contents. It checks the uploaded hashes. No provider login, APT signing key or personal access token is needed for these builds.
- The MSI is unsigned. The Debian download uses a hyphen for GitHub filenames and a tilde in the internal prerelease version. The APT workflow checks the internal version.

If using a private repository, enable GitHub Actions and allow the workflow to request `contents: write` for drafts. First run a build without a draft to check runner availability and package installation. Use [the manual build](#build-from-a-clean-release-commit) to investigate failures.

## Source and attribution

cdesk is GPL-3.0-only, copyright © 2026 demo-kode. Distribute the matching source archive at no charge beside the MSI and Debian package. Keep the archive accessible for every published build, including previous APT packages. See [GPLv3 section 6](https://spdx.org/licenses/GPL-3.0-only.html) and the included [license](LICENSE).

The source archive includes the project tree, Cargo dependencies, offline Cargo configuration and the exact whisper.cpp tarball from `voice/CMakeLists.txt`. It excludes Git history, credentials, toolchains and model weights. Windows users should extract to a short directory to avoid path-length limits. Extract `voice/whisper-source.tar.gz` to a build directory with `tar -xf` and pass the extracted directory via `-DFETCHCONTENT_SOURCE_DIR_WHISPER_CPP=/absolute/path/to/whisper.cpp-1.9.6` when configuring CMake offline.

- `THIRD-PARTY.txt` records the Cargo license inventory and notices. `python scripts/audit_notices.py` compares Cargo metadata with that inventory and checks notices for the two release targets. Fetch locked sources first if using a regular Git checkout.
- SQLite is bundled through libsqlite3-sys. The SQLCipher feature is off. [SQLite describes its public-domain status](https://sqlite.org/copyright.html).
- The CPU voice helper links whisper.cpp and ggml under MIT, and miniaudio under MIT-0. The optional model is downloaded separately on first use. No recordings or model weights ship in the packages.
- Six font families have separate OFL notices. Prompt Terminal retains its MIT notice. Codex, Claude Code and Git are external programs installed separately.
- Review changes to licenses, embedded resources and optional build features manually on dependency upgrades. Inventory checks do not constitute legal clearance.

## Build from a clean release commit

Use Python 3.12+, a current stable Rust toolchain with edition 2024, Git, CMake and a C/C++ toolchain. Windows builds use MSVC and WiX 4.0.6. Keep Windows build directories outside personal paths or use the compiler's path remapping options. On Linux use a current build host compatible with your target distribution. Set Rust's `--remap-path-prefix` in `RUSTFLAGS` for private source and dependency paths, and use C/C++ file-prefix maps as appropriate.

~~~sh
cargo fetch --locked
python scripts/audit_notices.py
cargo test --offline --locked --features fixtures
cargo clippy --offline --locked --all-targets --features fixtures -- -D warnings
cargo build --locked --offline --release --bin cdesk
cmake -S voice -B target/voice -DCMAKE_BUILD_TYPE=Release
cmake --build target/voice --config Release --target cdesk-voice
~~~

Build the production executable without the test feature. Release binaries contain the normal CLI and first-run wizard. For a Linux musl build, install the Rust target, supply a musl C compiler and pass `--target x86_64-unknown-linux-musl` to Cargo. The native voice helper needs desktop audio and AVX2 on x86-64. Use a baseline toolchain for the oldest supported glibc and strip helper debug information before packaging.

### Windows

~~~powershell
dotnet tool install wix --version 4.0.6 --tool-path .\target\wix
python packaging/build.py msi --app target/release/cdesk.exe --voice target/voice/Release/cdesk-voice.exe --wix target/wix/wix.exe
python scripts/check_release.py --wix target/wix/wix.exe (Get-ChildItem dist/*.msi).FullName
~~~

WiX installs under LocalAppData and appends the directory to the user's PATH. The MSI upgrade code is stable. The MSI third version field uses `patch × 1000 + alpha`, with 999 reserved for stable. See [Windows Installer version fields](https://learn.microsoft.com/en-us/windows/win32/msi/productversion). Increment the version for each public release. Sign before calculating the final checksums if using Authenticode.

### Debian and Ubuntu

~~~sh
bash tests/install-linux.sh
python3 packaging/build.py deb --app target/release/cdesk --voice target/voice/cdesk-voice
python3 scripts/check_release.py dist/*.deb
dpkg-deb --info dist/*.deb
~~~

The builder writes a [Debian binary package](https://manpages.debian.org/bookworm/dpkg-dev/deb.5.en.html) with no post-install scripts. The system owns `/usr/bin/cdesk`, its helper, terminal commands and fonts. Desktop users run `cdesk-setup` to configure their GNOME shortcuts. The alpha version uses a tilde so stable versions supersede it.

### Matching source

Run this from the clean release Git checkout with the exact upstream archive already downloaded. The packaging script checks the pinned upstream checksum and verifies offline Cargo metadata.

~~~sh
python3 packaging/source.py --whisper /path/to/whisper.cpp-1.9.6.tar.gz --out dist
~~~

Collect only the MSI, Debian package and matching source archive in a release directory. Generate `SHA256SUMS` there with `sha256sum *.msi *.deb *-source.tar.gz > SHA256SUMS`. Check the hashes, extract and rebuild the source, then attach these four assets to the same reviewed GitHub release. Include direct links to both installers and the matching source. Use a version tag such as `v0.21.0-alpha.62`.

## Signed APT on GitHub Pages

The [public channel](https://demo-kode.github.io/cdesk/) serves cdesk for Debian and Ubuntu amd64, including alpha releases. Publishing replaces the site's previous contents. Use a dedicated release repository and configure its Pages source as GitHub Actions. See [GitHub Pages workflows](https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages).

1. Use a dedicated APT signing key. Keep its primary secret offline. Put only an automation-ready, ASCII-armored signing subkey in the protected `apt-signing` environment secret `APT_SIGNING_KEY`. Set the full primary fingerprint in the environment variable `APT_SIGNING_FINGERPRINT`. The workflow needs noninteractive signing. Protect the environment with release approval and default-branch restrictions.
2. Publish and independently verify the release assets and checksum list. From the default branch run **Publish cdesk APT channel** with that release tag. Review the run and approve the `apt-signing` deployment. The workflow checks the package, source archive and hashes, creates signed metadata, tests a local APT download, then deploys only the public site. It installs by name in clean Debian and Ubuntu containers, compares the live download against the release, and checks removal.
3. Check the live fingerprint against the local public key. Publish the fingerprint, keyring package checksum and setup link in the release notes. If the setup package changes, update the checksum in the setup guide as well. The generated `cdesk-archive-keyring.deb` installs a source-specific public key, a deb822 source and a package preference. Client instructions are in [Getting started](GETTING_STARTED.md). See [Debian repository guidance](https://wiki.debian.org/DebianRepository/UseThirdParty) and [APT authentication](https://manpages.debian.org/bookworm/apt/apt-secure.8.en.html).
4. Keep the URL and signing identity stable. Plan a key transition and increment the keyring package version before rotating keys. Test clean installs, upgrades, uninstall, shortcut restoration and a signed update on supported systems.

For a local channel check on Debian or Ubuntu install `apt-utils`, `dpkg-dev` and `gnupg`. With a dedicated signing key available, run `bash packaging/apt.sh PACKAGE.deb HTTPS_BASE MATCHING_SOURCE_URL FINGERPRINT NEW_SITE_DIRECTORY` then `bash tests/apt.sh NEW_SITE_DIRECTORY`. This downloads through a temporary APT configuration without altering system sources.
