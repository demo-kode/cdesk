#!/usr/bin/env bash
# Run on a Debian-family build host without touching system sources or installing software.
set -euo pipefail
site=$(realpath "$1")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
dpkg-deb -x "$site/cdesk-archive-keyring.deb" bootstrap
cmp "$site/cdesk.gpg" bootstrap/usr/share/keyrings/cdesk.gpg
sed -e "s|^URIs: .*|URIs: file:$site|" -e "s|/usr/share/keyrings/|$tmp/bootstrap/usr/share/keyrings/|" \
    bootstrap/etc/apt/sources.list.d/cdesk.sources > cdesk.sources
mkdir -p lists/partial cache/archives/partial
touch status
opts=(-o "Dir::Etc::SourceList=$tmp/cdesk.sources" -o Dir::Etc::SourceParts=-
      -o "Dir::Etc::PreferencesParts=$tmp/bootstrap/etc/apt/preferences.d"
      -o "Dir::State::Lists=$tmp/lists" -o "Dir::State::status=$tmp/status" -o "Dir::Cache=$tmp/cache"
      -o APT::Update::Error-Mode=any)
apt-get "${opts[@]}" update
apt-get "${opts[@]}" download cdesk
cmp cdesk_*_amd64.deb "$site"/pool/main/c/cdesk/cdesk_*_amd64.deb
dpkg-deb -x cdesk_*_amd64.deb extracted
PATH="$tmp/extracted/usr/bin:$PATH" cdesk --version
test -x extracted/usr/bin/cdesk-setup
test -x extracted/usr/bin/cdesk-voice
