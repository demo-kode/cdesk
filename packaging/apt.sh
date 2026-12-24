#!/usr/bin/env bash
# Build a static APT channel in a new directory. Nothing is installed or published.
set -euo pipefail
[[ $# == 5 ]] || { echo "Usage: apt.sh FILE.deb HTTPS_BASE SOURCE_URL SIGNING_FINGERPRINT OUTPUT" >&2; exit 2; }
deb=$(realpath "$1")
base=${2%/}
source_url=$3
key=$4
[[ $base =~ ^https://[a-zA-Z0-9._/-]+$ && $source_url =~ ^https://[a-zA-Z0-9._/-]+$ ]]
[[ $key =~ ^[A-Fa-f0-9]{40}$ || $key =~ ^[A-Fa-f0-9]{64}$ ]]
[[ $(dpkg-deb -f "$deb" Package) == cdesk && $(dpkg-deb -f "$deb" Architecture) == amd64 ]]
version=$(dpkg-deb -f "$deb" Version)
[[ $version =~ ^[0-9.]+(~alpha\.[0-9]+)?-1$ ]]
mkdir "$5"
out=$(realpath "$5")
cd "$out"
index=dists/stable/main/binary-amd64
mkdir -p "$index" pool/main/c/cdesk
name="cdesk_${version}_amd64.deb"
cp "$deb" "pool/main/c/cdesk/$name"
dpkg-scanpackages --arch amd64 pool /dev/null > "$index/Packages"
gzip -n -9 -c "$index/Packages" > "$index/Packages.gz"
apt-ftparchive -o APT::FTPArchive::Release::Origin=cdesk \
    -o APT::FTPArchive::Release::Label=cdesk \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures=amd64 \
    -o APT::FTPArchive::Release::Components=main \
    release dists/stable > Release.tmp
mv Release.tmp dists/stable/Release

gpg --batch --export-options export-minimal --export "$key" > cdesk.gpg
test -s cdesk.gpg
primary=$(gpg --batch --with-colons --show-keys cdesk.gpg | awk -F: '$1=="fpr" && !n++ {print $10}')
[[ $primary == "${key^^}" ]]
gpg --batch --local-user "$key" --armor --detach-sign -o dists/stable/Release.gpg dists/stable/Release
gpg --batch --local-user "$key" --clearsign -o dists/stable/InRelease dists/stable/Release
gpgv --keyring "$out/cdesk.gpg" dists/stable/InRelease
gpgv --keyring "$out/cdesk.gpg" dists/stable/Release.gpg dists/stable/Release

# The bootstrap package contains only public files. The private key stays outside the site.
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
pkg=$tmp/keyring
mkdir -p "$pkg"/{DEBIAN,usr/share/keyrings,etc/apt/sources.list.d,etc/apt/preferences.d}
install -m 0644 cdesk.gpg "$pkg/usr/share/keyrings/cdesk.gpg"
cat > "$pkg/DEBIAN/control" <<EOF
Package: cdesk-archive-keyring
Version: 1.0-1
Section: misc
Priority: optional
Architecture: all
Maintainer: demo-kode <demo-kode@users.noreply.github.com>
Depends: ca-certificates
Description: cdesk APT source and repository-specific public key
EOF
cat > "$pkg/etc/apt/sources.list.d/cdesk.sources" <<EOF
Types: deb
URIs: $base
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/cdesk.gpg
EOF
cat > "$pkg/etc/apt/preferences.d/cdesk" <<EOF
Package: cdesk
Pin: release o=cdesk
Pin-Priority: 500

Package: *
Pin: release o=cdesk
Pin-Priority: -1
EOF
printf '%s\n' /etc/apt/sources.list.d/cdesk.sources /etc/apt/preferences.d/cdesk > "$pkg/DEBIAN/conffiles"
# Keep the bootstrap checksum stable across application releases.
epoch=$(gpg --batch --with-colons --show-keys cdesk.gpg | awk -F: '$1=="pub" {print $6}')
[[ $epoch =~ ^[0-9]+$ ]]
SOURCE_DATE_EPOCH="$epoch" dpkg-deb --root-owner-group -Zgzip --build "$pkg" cdesk-archive-keyring.deb
sha256sum cdesk-archive-keyring.deb "pool/main/c/cdesk/$name" > SHA256SUMS
gpg --batch --local-user "$key" --armor --detach-sign SHA256SUMS
gpgv --keyring "$out/cdesk.gpg" SHA256SUMS.asc SHA256SUMS
setup_sha=$(cut -d' ' -f1 < SHA256SUMS | head -n 1)
release_url=${source_url%/*}
release_url=${release_url/\/releases\/download\//\/releases\/tag\/}
cat > index.html <<EOF
<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Install cdesk on Debian and Ubuntu</title>
<style>
body{color:#d3f9e4;background:#071612;font:17px/1.6 system-ui,sans-serif;margin:6vh auto;padding:0 5%;max-width:48rem}
pre,code{font:0.94em/1.65 ui-monospace,monospace}pre{background:#102b24;padding:1rem;overflow:auto}
h1,a{color:#69f9af}h1{font:bold 2.5rem monospace;margin-bottom:0}h2{font-size:1.2rem;margin-top:2rem}
small{overflow-wrap:anywhere}a{text-underline-offset:.2em}
</style>
<main><h1>&gt; cdesk</h1>
<p>Signed APT repository for Debian and Ubuntu · amd64 · <a href="$release_url">$version</a></p>
<h2>Install once</h2>
<p>Download the <a href="cdesk-archive-keyring.deb">repository setup package</a>.
Compare its SHA-256 checksum with the <a href="$release_url">GitHub release</a> before installing.
Run these commands from the download folder.</p>
<pre>echo '$setup_sha  cdesk-archive-keyring.deb' | sha256sum -c - &amp;&amp;
sudo apt-get install ./cdesk-archive-keyring.deb &amp;&amp;
sudo apt-get update &amp;&amp;
sudo apt-get install cdesk</pre>
<p>Run <code>cdesk</code> in a trusted folder containing your Git repositories.
Choose Codex or Claude Code and sign in if prompted.</p>
<h2>Update</h2>
<pre>sudo apt-get update
sudo apt-get install --only-upgrade cdesk</pre>
<h2>Verify the repository</h2>
<p>The setup package limits trust to this source. The <a href="cdesk.gpg">public key</a> fingerprint is<br>
<small><code>$primary</code></small></p>
<p><a href="SHA256SUMS">Checksums</a> · <a href="SHA256SUMS.asc">Signature</a> ·
<a href="pool/main/c/cdesk/$name">Standalone package</a> ·
<a href="$source_url">Source and build scripts (GPLv3)</a></p></main></html>
EOF
