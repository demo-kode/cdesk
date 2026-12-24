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
dpkg-deb --root-owner-group -Zgzip --build "$pkg" cdesk-archive-keyring.deb
sha256sum cdesk-archive-keyring.deb "pool/main/c/cdesk/$name" > SHA256SUMS
gpg --batch --local-user "$key" --armor --detach-sign SHA256SUMS
cat > index.html <<EOF
<!doctype html><html lang="en"><meta charset="utf-8"><title>cdesk packages</title>
<h1>cdesk for Debian and Ubuntu</h1><p>amd64 · $version</p>
<p>Download the <a href="cdesk-archive-keyring.deb">repository setup package</a> once.
Check its <a href="SHA256SUMS">checksum</a> and the signing fingerprint against the release page.</p>
<pre>$key</pre>
<pre>sudo apt-get install ./cdesk-archive-keyring.deb
sudo apt-get update
sudo apt-get install cdesk</pre>
<p>Run <code>cdesk-setup</code> in GNOME to configure terminal shortcuts.
Run <code>cdesk</code> from the folder containing your repositories.</p>
<p><a href="pool/main/c/cdesk/$name">Standalone package</a> ·
<a href="$source_url">Corresponding source and build scripts (GPLv3)</a></p></html>
EOF
