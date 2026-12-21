#!/bin/sh
# Exercise the real preinstall timeout with simulated time and process state.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export TEST_RUN="$tmp"
sed "s|/var/run/mico-installing|$tmp/installing|g" packaging/macos/preinstall > "$tmp/preinstall"
cat > "$tmp/pgrep" <<'CHECK'
#!/bin/sh
case "$2" in
    *mico-gui*) test "$GUI" = active ;;
    *micod-coreaudio*) test "$(cat "$TEST_RUN/seconds")" -lt "$LIFETIME" ;;
    *) exit 2 ;;
esac
CHECK
cat > "$tmp/sleep" <<'TICK'
#!/bin/sh
echo "$(( $(cat "$TEST_RUN/seconds") + 1 ))" > "$TEST_RUN/seconds"
TICK
chmod +x "$tmp/pgrep" "$tmp/sleep"
export PATH="$tmp:$PATH"
echo 0 > "$tmp/seconds"
GUI=closed LIFETIME=22 sh "$tmp/preinstall"
test "$(cat "$tmp/seconds")" -eq 22
echo 0 > "$tmp/seconds"
if GUI=closed LIFETIME=60 sh "$tmp/preinstall"; then exit 1; fi
test "$(cat "$tmp/seconds")" -eq 30
echo 0 > "$tmp/seconds"
if GUI=active LIFETIME=0 sh "$tmp/preinstall"; then exit 1; fi
test ! -e "$tmp/installing"
test "$(cat "$tmp/seconds")" -eq 20
echo "Slow shutdown accepted, active GUI and persistent daemon vetoed"
