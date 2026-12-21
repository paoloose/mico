#!/bin/sh
# Install only inside disposable containers. No audio sockets or profiles are mounted.
set -eu
dist=$(realpath "$1")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
runtime=${CONTAINER_RUNTIME:-docker}
for file in mico-linux-amd64.deb mico-linux-x86_64.rpm mico-linux-x86_64.tar.gz; do
    curl -fsSL --retry 3 "https://github.com/paoloose/mico-the-micophone/releases/download/v0.5.2/$file" -o "$tmp/$file"
done
(cd "$tmp" && sha256sum -c -) <<'SUMS'
d9549bf14086713ec783fad0aa4f208fbb23e35a4e965151f168a485cc6e1209  mico-linux-amd64.deb
a8efc9809ae4d364095fa78f863c0d197ce3bf8a28411a8d142030ef77e7df2e  mico-linux-x86_64.rpm
8a06260974e2055e26c9c642bc679d12f6d21b7b87db0a3ef01c6476c26b4fe8  mico-linux-x86_64.tar.gz
SUMS
(cd "$dist" && sha256sum -c SHA256SUMS)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
for image in docker.io/library/debian:bookworm docker.io/library/fedora:latest; do
    "$runtime" run --rm -i -v "$tmp:/old:ro" -v "$dist:/new:ro" -e VERSION="$version" "$image" sh -eu <<'CONTAINER'
export DEBIAN_FRONTEND=noninteractive
mkdir -p "$HOME/.config/mico"
echo keep > "$HOME/.config/mico/test"
if command -v apt-get >/dev/null; then apt-get update; fi
for stage in old new; do
    if command -v apt-get >/dev/null; then
        apt-get install --no-install-recommends -y "/$stage/mico-linux-amd64.deb"
        dpkg-query -W mico
    else
        dnf install -y "/$stage/mico-linux-x86_64.rpm"
        rpm -q mico
    fi
    expected=$VERSION
    if [ "$stage" = old ]; then expected=0.5.2; fi
    test "$(mico --version)" = "mico $expected"
    (cd /usr/lib/mico && sha256sum -c --quiet SHA256SUMS)
    test "$(cat "$HOME/.config/mico/test")" = keep
done
CONTAINER
done
export HOME="$tmp/home" XDG_DATA_HOME="$tmp/data" MICO_PREFIX="$tmp/portable"
mkdir -p "$HOME"
for src in "$tmp" "$dist"; do
    unpack=$(mktemp -d "$tmp/unpack.XXXXXXXX")
    tar -xzf "$src/mico-linux-x86_64.tar.gz" -C "$unpack"
    sh "$unpack/mico/install.sh" --local
    expected=$version
    if [ "$src" = "$tmp" ]; then expected=0.5.2; fi
    test "$("$MICO_PREFIX/bin/mico" --version)" = "mico $expected"
    (cd "$MICO_PREFIX/lib/mico" && sha256sum -c --quiet SHA256SUMS)
done
test "$("$MICO_PREFIX"/lib/.mico-upgrade.*/previous/mico --version)" = 'mico 0.5.2'
