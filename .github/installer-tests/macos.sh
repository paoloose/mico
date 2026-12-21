#!/bin/sh
# Open an inert package with the system Installer, quit before installation,
# and verify cancellation notification and temporary media cleanup.
set -eu
[ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || exit 1
tmp=$(mktemp -d)
mkdir "$tmp/media"
pkg="$tmp/media/Install Mico.pkg"
mkdir "$tmp/scripts"
printf '#!/bin/sh\nexit 0\n' >"$tmp/scripts/postinstall"
chmod +x "$tmp/scripts/postinstall"
pkgbuild --nopayload --scripts "$tmp/scripts" --identifier io.github.paoloose.mico.cancellation-test --version 1 "$pkg"
# Use the actual notification, with a timeout so this unattended runner can
# dismiss it. Record invocation to distinguish cancellation from a shell error.
cat > "$tmp/alert" <<'SH'
#!/bin/sh
set -eu
[ "$1" = -e ]
/usr/bin/osascript -e "$2 giving up after 2" > "$ALERT_RESULT"
SH
chmod +x "$tmp/alert"
export ALERT_RESULT="$tmp/result"
sed "s|/usr/bin/osascript|$tmp/alert|" crates/mico-gui/src/updates/macos.sh > "$tmp/monitor"
# Only close a new Installer instance opened on this disposable runner.
cat > "$tmp/quit.swift" <<'SWIFT'
import AppKit
let id = Bundle(url: URL(fileURLWithPath: "/System/Library/CoreServices/Installer.app"))!.bundleIdentifier!
let existing = Set(NSRunningApplication.runningApplications(withBundleIdentifier: id).map(\.processIdentifier))
FileManager.default.createFile(atPath: CommandLine.arguments[1], contents: nil)
for _ in 0..<120 {
    RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    if let app = NSRunningApplication.runningApplications(withBundleIdentifier: id).first(where: {
        !existing.contains($0.processIdentifier) && $0.isFinishedLaunching
    }) {
        print("Quitting new Installer instance", app.processIdentifier)
        exit(app.terminate() ? 0 : 1)
    }
}
fatalError("Installer did not open")
SWIFT
swiftc "$tmp/quit.swift" -o "$tmp/quit"
"$tmp/quit" "$tmp/ready" &
quit_pid=$!
while [ ! -e "$tmp/ready" ]; do kill -0 "$quit_pid"; sleep 0.1; done
if /bin/sh "$tmp/monitor" "$pkg" "$tmp/media" 999.0.0; then
    echo 'Unexpected success for cancelled installation' >&2
    exit 1
fi
wait "$quit_pid"
test ! -e "$tmp/media"
grep -i 'gave up:true' "$ALERT_RESULT"
echo 'Installer quit, failure alert and cleanup verified'
