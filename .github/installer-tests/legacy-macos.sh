#!/bin/sh
# Exercise the legacy GUI/backend handshake only on a fresh hosted VM.
set -eu
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || exit 1
tmp=$(mktemp -d)
curl -fLsS --retry 3 https://github.com/paoloose/mico-the-micophone/releases/download/v0.5.2/mico-macos.dmg -o "$tmp/old.dmg"
echo "5894ba11274589fa44c3bfaa53dd43b08c8f5a1ca751a7fefb47962c97f15830  $tmp/old.dmg" | shasum -a 256 -c -
hdiutil attach -readonly -nobrowse -mountpoint "$tmp/media" "$tmp/old.dmg"
sudo installer -pkg "$tmp/media/Install Mico.pkg" -target /
hdiutil detach "$tmp/media"
backend='^/Applications/Mico[.]app/Contents/MacOS/micod-coreaudio( |$)'
for i in $(seq 1 20); do
    if pgrep -f "$backend" >/dev/null; then break; fi
    sleep 1
done
pgrep -f "$backend"
if sudo sh packaging/macos/preinstall 2>"$tmp/result"; then
    # A responsive managed server can exit when the GUI closes.
    if pgrep -f "$backend"; then exit 1; fi
    echo "Managed daemon exited before preinstall returned"
else
    # The legacy backend can block in AudioDeviceCreateIOProcID before accepting IPC.
    grep -Fx "Stop the Mico audio server before upgrading." "$tmp/result"
    pgrep -f "$backend"
    echo "Preinstall refused to replace the live legacy backend"
fi
test ! -e /var/run/mico-installing
