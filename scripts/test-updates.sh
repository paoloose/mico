#!/bin/sh
# Linux only. Run with xvfb-run -a -s '-screen 0 1360x900x24' sh scripts/test-updates.sh
# Use the debug GUI, an isolated HOME, stub CLI and daemon and an offline release.
set -eu
cd "$(dirname "$0")/.."
base=$(pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp" XDG_RUNTIME_DIR="$tmp/runtime" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data"
export XDG_STATE_HOME="$tmp/state" XDG_CACHE_HOME="$tmp/cache" MICO_PREFIX="$tmp/my prefix"
export PIPEWIRE_REMOTE=mico-offline-test PULSE_SERVER=unix:"$tmp/no-pulse"
unset WAYLAND_DISPLAY MICO_HOME DBUS_SESSION_BUS_ADDRESS
mkdir -p "$XDG_RUNTIME_DIR/mico" "$tmp/mico" "$tmp/tools" "$tmp/config"
cp scripts/install/install.sh packaging/linux/mico.desktop packaging/linux/mico.png "$tmp/mico/"
cd "$tmp/mico"
printf '#!/bin/sh\necho "$@" >> "$HOME/commands"\n' >mico
printf '#!/bin/sh\nexit 1\n' >micod
printf '#!/bin/sh\necho restarted >> "$HOME/log"\n' >mico-gui
chmod +x mico micod mico-gui
sha256sum mico micod mico-gui mico.png mico.desktop install.sh >SHA256SUMS
cd "$tmp"
tar -czf release.tar.gz mico
asset=mico-linux-x86_64.tar.gz
cp release.tar.gz "$asset"
openssl genpkey -algorithm ED25519 -out test-key.pem
MICO_TEST_UPDATE_PUBLIC_KEY=$(openssl pkey -in test-key.pem -pubout -outform DER | tail -c 32 | od -An -tx1 -v | tr -d ' \n')
export MICO_TEST_UPDATE_PUBLIC_KEY
MICO_UPDATE_PRIVATE_KEY="$(cat test-key.pem)" MICO_UPDATE_PUBLIC_KEY="$MICO_TEST_UPDATE_PUBLIC_KEY" \
    RELEASE_TAG=v999.0.1 sh "$base/scripts/sign-updates.sh" "$asset"
rm test-key.pem
digest=$(sha256sum release.tar.gz | cut -d' ' -f1)
echo "$digest  mico-linux-x86_64.tar.gz" >SHA256SUMS
cat > release.json <<JSON
{"tag_name":"v999.0.1","draft":false,"prerelease":false,"assets":[{"name":"mico-linux-x86_64.tar.gz","digest":"sha256:$digest","size":$(stat -c %s release.tar.gz)}]}
JSON
cat > tools/curl <<'MOCK'
#!/bin/sh
while [ "$#" -gt 1 ]; do
    if [ "$1" = -o ]; then shift; out=$1; fi
    shift
done
case "$1" in
    https://api.github.com/repos/paoloose/mico-the-micophone/releases/latest) cat "$HOME/release.json" ;;
    https://github.com/paoloose/mico-the-micophone/releases/download/v999.0.1/mico-linux-x86_64.tar.gz.sig) cat "$HOME/mico-linux-x86_64.tar.gz.sig" ;;
    https://github.com/paoloose/mico-the-micophone/releases/download/v999.0.1/mico-linux-x86_64.tar.gz)
        head -c 512 "$HOME/release.tar.gz" >"$out"
        if [ -f "$HOME/pause" ]; then
            echo $$ > "$HOME/download-pid"
            exec sleep 60
        fi
        cp "$HOME/release.tar.gz" "$out" ;;
    https://github.com/paoloose/mico-the-micophone/releases/latest/download/SHA256SUMS) cp "$HOME/SHA256SUMS" "$out" ;;
    https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-linux-x86_64.tar.gz)
        if [ -e "$HOME/interrupt" ]; then
            head -c 16 "$HOME/release.tar.gz" >"$out"
            exit 18
        fi
        cp "$HOME/release.tar.gz" "$out" ;;
    *) exit 1 ;;
esac
MOCK
chmod +x tools/curl
export PATH="$tmp/tools:$PATH"
echo sentinel > config/preferences
python3 "$base/scripts/update-test-daemon.py" &
server=$!
trap 'kill "$server" 2>/dev/null || :; rm -rf "$tmp"' EXIT
for mode in external gui; do
    rm -f listeners-0 listeners-1
    sh mico/install.sh --local
    desktop-file-validate "$tmp/data/applications/mico.desktop"
    cp "$base/target/debug/mico-gui" "$MICO_PREFIX/lib/mico/mico-gui"
    if [ "$mode" = external ]; then
        cp SHA256SUMS valid
        echo "bad  mico-linux-x86_64.tar.gz" >SHA256SUMS
        if sh "$base/scripts/install/install.sh"; then exit 1; fi
        cmp "$base/target/debug/mico-gui" "$MICO_PREFIX/bin/mico-gui"
        mv valid SHA256SUMS
        touch interrupt
        if sh "$base/scripts/install/install.sh"; then exit 1; fi
        rm interrupt
        cmp "$base/target/debug/mico-gui" "$MICO_PREFIX/bin/mico-gui"
    fi
    "$MICO_PREFIX/bin/mico-gui" &
    pid=$!
    id=$(timeout 25 xdotool search --sync --onlyvisible --name 'Mico the Micophone' | head -1)
    sleep 2
    xprop -id "$id" WM_CLASS | grep '"mico"'
    xprop -len 300000 -id "$id" 32c _NET_WM_ICON | head -c 120 | grep ' = 256, 256'
    import -window "$id" "$base/target/update-offer.png"
    if [ "$mode" = gui ]; then
        touch pause
        xdotool mousemove --window "$id" 217 12 click 1
        timeout 15 sh -c 'while [ ! -s download-pid ]; do sleep 0.1; done'
        sleep 0.5
        import -window "$id" "$base/target/update-progress.png"
        xdotool mousemove --window "$id" 492 12 click 1
        timeout 10 sh -c 'while kill -0 "$(cat download-pid)" 2>/dev/null; do sleep 0.1; done'
        test ! -e commands
        test ! -e log
        rm pause
        sleep 0.5
        xdotool mousemove --window "$id" 217 12 click 1
    else
        # Re-running the download command must detect this user installation.
        sh "$base/scripts/install/install.sh"
    fi
    sleep 1
    kill -0 "$pid"
    test ! -e commands
    touch listeners-1
    sleep 1
    kill -0 "$pid"
    test ! -e commands
    import -window "$id" "$base/target/update-waiting.png"
    touch listeners-0
    if ! timeout 20 tail --pid="$pid" -f /dev/null; then
        kill "$pid"
        echo "No restart after $mode upgrade" >&2
        exit 1
    fi
    wait "$pid"
    sleep 2
    test "$(cat config/preferences)" = sentinel
    test "$(cat log)" = restarted
    test "$(tail -1 commands)" = 'daemon update-stop'
    if [ "$mode" = gui ]; then grep -qx 'daemon update-check' commands; fi
    unlink log
    unlink commands
    echo "$mode upgrade passed"
done
