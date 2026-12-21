#!/bin/sh
# Exercise the actual installer and restart helper without a display or daemon.
set -eu
cd "$(dirname "$0")/.."
helper=$PWD/crates/mico-gui/src/updates/restart.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp"
mkdir "$tmp/tools" "$tmp/release"
export PATH="$tmp/tools:$PATH"
printf '#!/bin/sh\necho "$*" >> "$HOME/notices"\n' >"$tmp/tools/notify-send"
chmod +x "$tmp/tools/notify-send"
cp scripts/install/install.sh "$tmp/release/"
cd "$tmp/release"
root="$tmp/installed mico"
cat > mico <<'CLI'
#!/bin/sh
echo "$*" >> "$HOME/commands"
case "$*" in
    'daemon update-stop') test ! -f "$HOME/refuse" ;;
    '--no-start status') exit 0 ;;
    *) exit 9 ;;
esac
CLI
gui() {
    printf '#!/bin/sh\n%s\n' "$1" >mico-gui
    chmod +x mico mico-gui
    sha256sum mico mico-gui install.sh >SHA256SUMS
    sh install.sh --local "$root"
}
gui 'echo previous >> "$HOME/log"'
old=$(stat -c %d:%i "$root")
# Competing installer cannot move the current tree.
if flock "$tmp" sh install.sh --local "$root"; then exit 1; fi
test "$(stat -c %d:%i "$root")" = "$old"
# Simulate exhausting storage while staging. Even a partial copy must not
# replace the old installation.
cat > "$tmp/tools/cp" <<'COPY'
#!/bin/sh
mkdir "$3"
echo partial > "$3/mico"
echo "No space left on device" >&2
exit 1
COPY
chmod +x "$tmp/tools/cp"
if sh install.sh --local "$root"; then exit 1; fi
rm "$tmp/tools/cp"
test "$(stat -c %d:%i "$root")" = "$old"
(cd "$root" && sha256sum -c --quiet SHA256SUMS)
# A failed stop must never launch the replacement, even if it is executable.
gui 'echo unexpected >> "$HOME/log"'
touch "$tmp/refuse"
if sh "$helper" 99999999 "$root" "$old"; then exit 1; fi
test ! -e "$tmp/log"
test "$(stat -c %d:%i "$root")" = "$old"
grep -q 'Could not stop' "$tmp/notices"
rm "$tmp/refuse"
# An executable that dies at startup restores and relaunches the exact old tree.
gui 'exit 42'
sh "$helper" 99999999 "$root" "$old"
test "$(cat "$tmp/log")" = previous
test "$(stat -c %d:%i "$root")" = "$old"
# Healthy process plus a responding backend completes the handoff.
gui 'sleep 3'
sh "$helper" 99999999 "$root" "$old"
grep -qx -- '--no-start status' "$tmp/commands"
test "$(stat -c %d:%i "$root")" != "$old"
echo "Updater locking, stop refusal, recovery and health checks passed"
# Two successive upgrades keep one clean backup. Local additions and changes
# are never discarded by retention.
gui 'exit 0'
gui 'exit 0'
test "$(find "$tmp" -type d -name previous | wc -l)" = 1
echo user-data > "$root/local-file"
gui 'exit 0'
gui 'exit 0'
test "$(find "$tmp" -name local-file -exec cat {} \;)" = user-data
test "$(find "$tmp" -type d -name previous | wc -l)" = 2
echo 'Backup retention passed'
