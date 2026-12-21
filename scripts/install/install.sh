#!/bin/sh
# Installs Mico the Micophone from its latest GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/paoloose/mico-the-micophone/main/scripts/install/install.sh | sh
#
# Linux: the .deb (apt) or .rpm (dnf, zypper) when you have sudo, otherwise the portable
# tarball in ~/.local. macOS: the disk image's installer. The download's SHA-256 is checked
# against the release's checksums before anything is installed.
# MICO_INSTALL=tarball forces the portable build; MICO_PREFIX changes where it goes.
set -eu

REPO="https://github.com/paoloose/mico-the-micophone"
BASE="$REPO/releases/latest/download"

say() { printf '\033[1mmico:\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mmico:\033[0m %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

if [ "${1:-}" = --local ]; then
    : # no network tools required for an extracted archive
elif have curl; then
    fetch() { curl -q -fL --proto '=https' --tlsv1.2 --progress-bar -o "$2" "$1"; }
elif have wget; then
    fetch() { wget -q --https-only -O "$2" "$1"; }
else
    die "install curl or wget first"
fi

sha256() {
    if have sha256sum; then sha256sum "$1" | cut -d' ' -f1
    elif have shasum; then shasum -a 256 "$1" | cut -d' ' -f1
    else die "no sha256sum or shasum to verify the download"
    fi
}

# verify FILE NAME SUMS: SUMS lists "<hash>  NAME" lines.
verify() {
    want=$(grep "  $2\$" "$3" | cut -d' ' -f1 | head -n1)
    [ -n "$want" ] || die "$2 is not in the release checksums"
    [ "$(sha256 "$1")" = "$want" ] || die "$2 does not match its checksum; nothing was installed"
}

as_root() {
    if [ "$(id -u)" = 0 ]; then "$@"
    elif have sudo; then sudo "$@"
    else return 1
    fi
}

tmp=$(mktemp -d)
work=
mac_mount=
cleanup() {
    # Restore the old installation if interrupted between the two renames.
    if [ -n "$work" ] && [ -d "$work/previous" ] && [ ! -e "$dest" ]; then
        mv -T "$work/previous" "$dest"
    fi
    if [ -n "$mac_mount" ]; then
        hdiutil detach -quiet "$mac_mount" || return 1
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 1' INT TERM HUP

# Only prune a pristine backup created by this installer for the same path.
# Unknown files, changed binaries, symlinks and failed upgrades stay untouched.
prune_backup() (
    set -e
    backup=$1
    [ ! -L "$backup" ] && [ ! -L "$backup/previous" ] || exit 1
    [ -f "$backup/destination" ] && [ ! -L "$backup/destination" ] || exit 1
    cmp -s "$work/destination" "$backup/destination" || exit 1
    cd "$backup/previous" || exit 1
    [ -f SHA256SUMS ] && [ -x mico-gui ] && [ -x mico ] || exit 1
    find . ! -type d ! -type f -print > "$tmp/special" || exit 1
    [ ! -s "$tmp/special" ] || exit 1
    find . -type f ! -path ./SHA256SUMS -printf '%P\0' > "$tmp/files" || exit 1
    xargs -0 -r sha256sum -- < "$tmp/files" > "$tmp/actual" || exit 1
    LC_ALL=C sort "$tmp/actual" -o "$tmp/actual" || exit 1
    LC_ALL=C sort SHA256SUMS > "$tmp/expected" || exit 1
    cmp -s "$tmp/actual" "$tmp/expected" || exit 1
    # Remove only the files we enumerated. A concurrent addition survives.
    xargs -0 -r rm -- < "$tmp/files" || exit 1
    rm SHA256SUMS || exit 1
    find . -depth -mindepth 1 -type d -empty -delete || exit 1
    cd "$parent" || exit 1
    rmdir "$backup/previous" && rm "$backup/destination" && rmdir "$backup"
)

# Also shipped inside the archive. Both the GUI and the one-line installer use
# this path. Never unpack a new version over a running executable.
install_tree() {
    src=$1
    prefix=${MICO_PREFIX:-$HOME/.local}
    dest=${2:-$prefix/lib/mico}
    case "$dest" in /*) ;; *) die "use an absolute install path" ;; esac
    parent=$(dirname "$dest")
    mkdir -p "$parent"
    # Share the directory lock with the restart and recovery helper.
    exec 9<"$parent"
    flock -n 9 || die "could not lock $parent for an update"
    if [ "$#" = 1 ]; then
        for binary in mico mico-gui; do
            path=$prefix/bin/$binary
            [ ! -e "$path" ] || [ "$(readlink "$path" || true)" = "$dest/$binary" ] ||
                die "refusing to overwrite $path"
        done
        case "$dest" in *['"\$`%|&']*) die "unsupported character in launcher path" ;; esac
    fi
    [ ! -L "$dest" ] || die "refusing to replace a symlink"
    [ ! -e "$dest" ] || { [ -f "$dest/SHA256SUMS" ] && [ -x "$dest/mico-gui" ]; } ||
        die "$dest is not a Mico installation"
    (cd "$src" && sha256sum -c --quiet SHA256SUMS) || die "damaged Mico archive"
    work=$(mktemp -d "$parent/.mico-upgrade.XXXXXXXX")
    cp -a "$src" "$work/new"
    # Newer coreutils can atomically exchange nonempty directories.
    if [ -e "$dest" ] && mv --exchange -T "$work/new" "$dest" 2>/dev/null; then
        mv -T "$work/new" "$work/previous"
    else
        if [ -e "$dest" ]; then
            mv -T "$dest" "$work/previous"
        fi
        mv -T "$work/new" "$dest" || die "could not replace Mico"
    fi
    # Preserve files added locally. Never recursively delete an install folder.
    if [ -d "$work/previous" ]; then
        say "previous installation saved in $work/previous"
        printf '%s\n' "$dest" > "$work/destination"
        for backup in "$parent"/.mico-upgrade.*; do
            [ "$backup" != "$work" ] || continue
            [ -d "$backup/previous" ] || continue
            prune_backup "$backup" || :
        done
    else
        rmdir "$work"
    fi
    [ "$#" = 1 ] || return 0
    mkdir -p "$prefix/bin"
    for binary in mico mico-gui; do
        ln -sfnT "$dest/$binary" "$prefix/bin/$binary"
    done
    if [ -f "$dest/mico.desktop" ]; then
        share=${XDG_DATA_HOME:-$HOME/.local/share}
        mkdir -p "$share/applications" "$share/icons/hicolor/256x256/apps"
        cp "$dest/mico.png" "$share/icons/hicolor/256x256/apps/mico.png"
        # Desktop launchers don't inherit a shell's PATH.
        sed "s|^Exec=.*|Exec=\"$dest/mico-gui\"|" "$dest/mico.desktop" > "$share/applications/mico.desktop"
    fi
    case ":$PATH:" in *":$prefix/bin:"*) ;; *) say "add $prefix/bin to your PATH" ;; esac
}

install_linux() {
    [ "$(uname -m)" = x86_64 ] || die "Mico's Linux builds are for x86-64; build from source: $REPO#building"
    have pipewire || have pw-cli || say "Mico needs PipeWire; your desktop may not be running it."
    fetch "$BASE/SHA256SUMS" "$tmp/SHA256SUMS"
    kind=${MICO_INSTALL:-}
    if [ -z "$kind" ]; then
        if [ -f "${MICO_PREFIX:-$HOME/.local}/lib/mico/SHA256SUMS" ]; then kind=tarball
        elif [ -x /usr/lib/mico/mico-gui ] && have rpm && rpm -qf /usr/lib/mico/mico-gui >/dev/null 2>&1; then kind=rpm
        elif [ -x /usr/lib/mico/mico-gui ] && have dpkg-query && dpkg-query -S /usr/lib/mico/mico-gui >/dev/null 2>&1; then kind=deb
        elif have apt-get && (have sudo || [ "$(id -u)" = 0 ]); then kind=deb
        elif (have dnf || have zypper) && (have sudo || [ "$(id -u)" = 0 ]); then kind=rpm
        else kind=tarball
        fi
    fi
    case $kind in
    deb)
        f=mico-linux-amd64.deb
        say "downloading $f"
        fetch "$BASE/$f" "$tmp/$f"
        verify "$tmp/$f" "$f" "$tmp/SHA256SUMS"
        as_root apt-get install -y "$tmp/$f"
        ;;
    rpm)
        f=mico-linux-x86_64.rpm
        say "downloading $f"
        fetch "$BASE/$f" "$tmp/$f"
        verify "$tmp/$f" "$f" "$tmp/SHA256SUMS"
        if have dnf; then as_root dnf install -y "$tmp/$f"; else as_root zypper --non-interactive install "$tmp/$f"; fi
        ;;
    tarball)
        f=mico-linux-x86_64.tar.gz
        say "downloading $f"
        fetch "$BASE/$f" "$tmp/$f"
        verify "$tmp/$f" "$f" "$tmp/SHA256SUMS"
        tar -xzf "$tmp/$f" -C "$tmp"
        install_tree "$tmp/mico"
        ;;
    *) die "MICO_INSTALL must be deb, rpm or tarball" ;;
    esac
    say "installed. Open Mico from your applications, or run: mico-gui"
}

install_macos() {
    f=mico-macos.dmg
    say "downloading $f (Apple silicon and Intel)"
    fetch "$BASE/$f" "$tmp/$f"
    fetch "$BASE/$f.sha256" "$tmp/$f.sha256"
    want=$(cut -d' ' -f1 "$tmp/$f.sha256")
    [ "$(sha256 "$tmp/$f")" = "$want" ] || die "$f does not match its checksum; nothing was installed"
    mnt="$tmp/mnt"
    mkdir "$mnt"
    hdiutil attach -readonly -nobrowse -quiet -mountpoint "$mnt" "$tmp/$f"
    mac_mount=$mnt
    cp "$mnt/Install Mico.pkg" "$tmp/Install Mico.pkg"
    hdiutil detach -quiet "$mnt"
    mac_mount=
    say "Installing Mico and its microphone driver requires an administrator password. Audio will pause briefly."
    sudo /usr/sbin/installer -pkg "$tmp/Install Mico.pkg" -target / || die "the installer did not finish"
    say "installed. Mico is in your Applications folder."
}

if [ "${1:-}" = --local ]; then
    shift
    install_tree "$(cd "$(dirname "$0")" && pwd)" "$@"
    exit 0
fi

case $(uname -s) in
Linux) install_linux ;;
Darwin) install_macos ;;
*) die "on Windows, run in PowerShell: irm https://raw.githubusercontent.com/paoloose/mico-the-micophone/main/scripts/install/install.ps1 | iex" ;;
esac
