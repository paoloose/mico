#!/bin/sh
# Install only inside disposable containers. No audio sockets or profiles are mounted.
set -eu
dist=$(realpath "$1")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
runtime=${CONTAINER_RUNTIME:-docker}
for file in mico-linux-amd64.deb mico-linux-x86_64.rpm mico-linux-x86_64.tar.gz; do
    curl -fsSL --retry 3 "https://github.com/paoloose/mico-the-micophone/releases/download/v0.4.6/$file" -o "$tmp/$file"
done
(cd "$tmp" && sha256sum -c -) <<'SUMS'
1102c1821999ee58c567dc114057373708c3efaa637a951c4f7c158860a7ef02  mico-linux-amd64.deb
4e7b0d57e436f516bba07fe1e24d7fb96d9ceb5a197d36365abe8c5f9dc72a97  mico-linux-x86_64.rpm
c0df0f48c565a76e8d4eff2ae91a2908225d9c7027d214e1c877de7213d44a22  mico-linux-x86_64.tar.gz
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
    if [ "$stage" = old ]; then expected=0.4.6; fi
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
    if [ "$src" = "$tmp" ]; then expected=0.4.6; fi
    test "$("$MICO_PREFIX/bin/mico" --version)" = "mico $expected"
    (cd "$MICO_PREFIX/lib/mico" && sha256sum -c --quiet SHA256SUMS)
done
test "$("$MICO_PREFIX"/lib/.mico-upgrade.*/previous/mico --version)" = 'mico 0.4.6'
