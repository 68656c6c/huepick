#!/usr/bin/env bash
# flatpak.sh <out.flatpak>: builds the Flatpak into one file, on a Debian or
# Ubuntu that may have neither flatpak nor its builder yet, as CI's is.
set -euo pipefail
id=io.github._68656c6c.huepick
out=$1
work=$(mktemp -d)
if ! command -v flatpak-builder > /dev/null; then
  sudo apt-get update -qq
  sudo apt-get install -yqq flatpak flatpak-builder
fi
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists flathub "$flathub"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
  --state-dir="$work/state" --repo="$work/repo" "$work/build" "packaging/linux/$id.yml"
flatpak build-bundle --runtime-repo="$flathub" "$work/repo" "$out" "$id"
