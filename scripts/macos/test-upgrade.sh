#!/bin/sh
# Disposable GitHub runners only. Installing the HAL driver restarts Core Audio.
set -eu
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || exit 1
tmp=$(mktemp -d)
mount=$tmp/mount
mkdir "$mount"
trap 'hdiutil detach "$mount" >/dev/null 2>&1 || :' EXIT
curl -fLsS --retry 3 https://github.com/paoloose/mico-the-micophone/releases/download/v0.5.2/mico-macos.dmg -o "$tmp/old.dmg"
echo "5894ba11274589fa44c3bfaa53dd43b08c8f5a1ca751a7fefb47962c97f15830  $tmp/old.dmg" | shasum -a 256 -c -
install_image() {
    hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$1"
    if ! sudo installer -verboseR -pkg "$mount/Install Mico.pkg" -target /; then
        # Installer otherwise reduces preinstall vetoes to a generic error.
        sudo tail -n 300 /var/log/install.log | grep -Ei 'mico|preinstall|postinstall' || :
        ps -ax -o pid,etime,command | grep '^ *[0-9].*/Applications/Mico[.]app/Contents/MacOS/' || :
        exit 1
    fi
    hdiutil detach "$mount"
    for id in io.github.paoloose.mico io.github.paoloose.mico.driver; do
        pkgutil --pkg-info "$id" | grep -Fx "version: $2"
    done
    codesign --verify --deep --strict /Applications/Mico.app
    test "$(/Applications/Mico.app/Contents/MacOS/mico --version)" = "mico $2"
}
# The legacy backend can hang in AudioDeviceCreateIOProcID on hosted VMs. Exercise
# the offline upgrade here, and the live daemon veto on a separate VM.
# Only the baseline GUI inherits this unsupported backend selection.
test -z "$(launchctl getenv MICO_BACKEND || :)"
trap 'launchctl unsetenv MICO_BACKEND || :; hdiutil detach "$mount" >/dev/null 2>&1 || :' EXIT
launchctl setenv MICO_BACKEND offline-test
install_image "$tmp/old.dmg" 0.5.2
pgrep -f '^/Applications/Mico[.]app/Contents/MacOS/mico-gui( |$)' >/dev/null
launchctl unsetenv MICO_BACKEND
trap 'hdiutil detach "$mount" >/dev/null 2>&1 || :' EXIT
profile="$HOME/Library/Application Support/mico"
mkdir -p "$profile"
echo preserved > "$profile/upgrade-test"
image=$1
version=${image##*/mico-macos-}
install_image "$image" "${version%.dmg}"
test "$(cat "$profile/upgrade-test")" = preserved
