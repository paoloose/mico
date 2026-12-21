#!/bin/sh
# Diagnose the legacy GUI/backend handshake only on a fresh hosted VM.
set -eu
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || exit 1
tmp=$(mktemp -d)
curl -fLsS --retry 3 https://github.com/paoloose/mico-the-micophone/releases/download/v0.4.6/mico-macos.dmg -o "$tmp/old.dmg"
echo "377efd55f8300252df479450127bcfe0d1dfb35fd390ccaeca342d0053448c0a  $tmp/old.dmg" | shasum -a 256 -c -
hdiutil attach -readonly -nobrowse -mountpoint "$tmp/media" "$tmp/old.dmg"
sudo installer -pkg "$tmp/media/Install Mico.pkg" -target /
hdiutil detach "$tmp/media"
cli=/Applications/Mico.app/Contents/MacOS/mico
sleep 5
"$cli" --no-start status || :
if ! sudo sh packaging/macos/preinstall; then
    tail -40 "$HOME/Library/Application Support/mico/micod.log" || :
    for pid in $(pgrep -f '^/Applications/Mico[.]app/Contents/MacOS/micod-coreaudio'); do
        sample "$pid" 1 -file "$tmp/stack" && head -120 "$tmp/stack" || :
    done
    "$cli" --no-start status || :
    "$cli" daemon stop
    sudo sh packaging/macos/preinstall
fi
