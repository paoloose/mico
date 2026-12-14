#!/bin/sh
# Linux only. Run with xvfb-run -a -s '-screen 0 1360x900x24' sh scripts/test-updates.sh
# Use the debug GUI, an isolated HOME, stub CLI and daemon and an offline release.
set -eu
cd "$(dirname "$0")/.."
base=$(pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp" XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data"
export XDG_STATE_HOME="$tmp/state" XDG_CACHE_HOME="$tmp/cache" MICO_PREFIX="$tmp/my prefix"
export PIPEWIRE_REMOTE=mico-offline-test PULSE_SERVER=unix:"$tmp/no-pulse"
unset WAYLAND_DISPLAY
mkdir "$tmp/mico" "$tmp/tools" "$tmp/config"
cp scripts/install/install.sh packaging/linux/mico.desktop packaging/linux/mico.png "$tmp/mico/"
cd "$tmp/mico"
printf '#!/bin/sh\necho "$@" >> "$HOME/commands"\n' >mico
printf '#!/bin/sh\nexit 1\n' >micod
printf '#!/bin/sh\necho restarted >> "$HOME/log"\n' >mico-gui
chmod +x mico micod mico-gui
sha256sum mico micod mico-gui mico.png mico.desktop install.sh >SHA256SUMS
cd "$tmp"
tar -czf release.tar.gz mico
digest=$(sha256sum release.tar.gz | cut -d' ' -f1)
echo "$digest  mico-linux-x86_64.tar.gz" >SHA256SUMS
cat > release.json <<JSON
{"tag_name":"v999.0.1","draft":false,"prerelease":false,"assets":[{"name":"mico-linux-x86_64.tar.gz","digest":"sha256:$digest"}]}
JSON
cat > tools/curl <<'MOCK'
#!/bin/sh
while [ "$#" -gt 1 ]; do
    if [ "$1" = -o ]; then shift; out=$1; fi
    shift
done
case "$1" in
    https://api.github.com/repos/paoloose/mico-the-micophone/releases/latest) cat "$HOME/release.json" ;;
    https://github.com/paoloose/mico-the-micophone/releases/download/v999.0.1/mico-linux-x86_64.tar.gz) cp "$HOME/release.tar.gz" "$out" ;;
    https://github.com/paoloose/mico-the-micophone/releases/latest/download/SHA256SUMS) cp "$HOME/SHA256SUMS" "$out" ;;
    https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-linux-x86_64.tar.gz) cp "$HOME/release.tar.gz" "$out" ;;
    *) exit 1 ;;
esac
MOCK
chmod +x tools/curl
export PATH="$tmp/tools:$PATH"
echo sentinel > config/preferences
for mode in external gui; do
    sh mico/install.sh --local
    desktop-file-validate "$tmp/data/applications/mico.desktop"
    cp "$base/target/debug/mico-gui" "$MICO_PREFIX/lib/mico/mico-gui"
    if [ "$mode" = external ]; then
        cp SHA256SUMS valid
        echo "bad  mico-linux-x86_64.tar.gz" >SHA256SUMS
        if sh "$base/scripts/install/install.sh"; then exit 1; fi
        cmp "$base/target/debug/mico-gui" "$MICO_PREFIX/bin/mico-gui"
        mv valid SHA256SUMS
    fi
    "$MICO_PREFIX/bin/mico-gui" &
    pid=$!
    id=$(timeout 25 xdotool search --sync --onlyvisible --name 'Mico the Micophone' | head -1)
    sleep 2
    xprop -id "$id" WM_CLASS | grep '"mico"'
    xprop -len 300000 -id "$id" 32c _NET_WM_ICON | head -c 120 | grep ' = 256, 256'
    import -window "$id" "$base/target/update-offer.png"
    if [ "$mode" = gui ]; then
        xdotool mousemove --window "$id" 217 12 click 1
    else
        # Re-running the download command must detect this user installation.
        sh "$base/scripts/install/install.sh"
    fi
    if ! timeout 20 tail --pid="$pid" -f /dev/null; then
        kill "$pid"
        echo "No restart after $mode upgrade" >&2
        exit 1
    fi
    wait "$pid"
    sleep 1
    test "$(cat config/preferences)" = sentinel
    test "$(cat log)" = restarted
    test "$(cat commands)" = 'daemon stop'
    unlink log
    unlink commands
    echo "$mode upgrade passed"
done
