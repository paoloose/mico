# Installer may close Mico. Its exit alone doesn't imply that either package
# was installed, so verify both receipts and the installed app version.
trap 'unlink "$1" && rmdir "$2"' EXIT
version=$3
receipt() {
    /usr/sbin/pkgutil --pkg-info "$1" | /usr/bin/grep -Fxq "version: $version"
}
if /usr/bin/open -n -W "$1" &&
    receipt io.github.paoloose.mico &&
    receipt io.github.paoloose.mico.driver &&
    [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' /Applications/Mico.app/Contents/Info.plist)" = "$3" ]; then
    exit 0
fi
/usr/bin/osascript -e 'display alert "Mico update incomplete" message "Installation was cancelled or could not be verified. Reopen Mico and try again."'
exit 1
