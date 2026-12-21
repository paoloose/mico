# The old GUI must release its connection before checking the daemon again.
set -eu
pid=$1
root=$2
old=$3
parent=$(dirname "$root")
report() {
    echo "Mico update: $*" >&2
    if command -v notify-send >/dev/null; then
        notify-send 'Mico update' "$*" || :
    fi
}
exec 9<"$parent"
flock -n 9 || { report "Another update is running."; exit 1; }
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
cd "$root"
sha256sum -c --quiet SHA256SUMS || { report "Installed files failed verification."; exit 1; }
cd "$parent"
previous=
if [ -f "$root/install.sh" ] && [ "$root" != /usr/lib/mico ]; then
    for backup in "$parent"/.mico-upgrade.*/previous; do
        [ -d "$backup" ] && [ ! -L "$backup" ] || continue
        if [ "$(stat -c %d:%i "$backup")" = "$old" ]; then
            previous=$backup
            break
        fi
    done
fi
restore() {
    [ -n "$previous" ] || return 1
    work=$(dirname "$previous")
    if ! mv --exchange -T "$root" "$previous" 2>/dev/null; then
        mv -T "$root" "$work/failed" || return 1
        mv -T "$previous" "$root" || { mv -T "$work/failed" "$root"; return 1; }
    else
        mv -T "$previous" "$work/failed"
    fi
}
if ! "${previous:-$root}/mico" daemon update-stop; then
    if restore; then
        report "Could not stop audio safely. Previous version restored. Reopen Mico when ready."
    else
        report "Could not stop audio safely. Finish calls, save recordings and restart Mico manually."
    fi
    exit 1
fi
"$root/mico-gui" 9<&- &
child=$!
# Only roll back after a failed process has exited. Never replace a live GUI
# because audio initialization is slow or the user has closed it normally.
n=0
while kill -0 "$child" 2>/dev/null; do
    sleep 1
    if kill -0 "$child" 2>/dev/null && "$root/mico" --no-start status >/dev/null 2>&1; then
        exit 0
    fi
    n=$((n + 1))
    if [ "$n" -ge 20 ]; then
        report "Mico started but audio did not respond. Check Session details."
        exit 1
    fi
done
if wait "$child"; then exit 0; fi
if [ -n "$previous" ] && "$root/mico" daemon update-stop && restore; then
    report "Mico failed to start. Restored the previous version."
    exec "$root/mico-gui" 9<&-
fi
report "Mico failed to start. Reinstall Mico before trying again."
exit 1
