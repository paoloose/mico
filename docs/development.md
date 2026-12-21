# Development

Build requirements are in the [README](../README.md#building).

## Checks

```sh
sh scripts/check.sh        # fmt, clippy -D warnings, all tests, integration tests with rt-check
sh scripts/check-macos.sh  # clippy for aarch64-apple-darwin (part of check.sh when installed)
sh scripts/check-windows.sh  # clippy for x86_64-pc-windows-msvc (part of check.sh when installed)
```

With `rustup target add aarch64-apple-darwin` the gate also compile-checks and lints the
workspace for macOS. On a Mac, `cargo test` covers the macOS crates' unit tests; the audio
path is checked by hand:

```sh
MICO_MAC_TARGETS=aarch64-apple-darwin sh scripts/package-macos.sh   # the .dmg, one arch
sh scripts/macos/e2e.sh /Applications/Mico.app/Contents/MacOS hello  # records Mico Mic, also as calls do
swiftc scripts/macos/probe.swift -o probe && ./probe props          # driver state
log show --last 5m --predicate 'eventMessage BEGINSWITH "Mico Mic:"' # driver clients
```

macOS gives silence to recorders without microphone access, and over SSH every recording is
one of those: run `e2e.sh` from a terminal app that has it. A driver crash shows up as
`com.apple.audio.Core-Audio-Driver-Service.helper-*.ips` in `/Library/Logs/DiagnosticReports`,
with Mico Mic missing from System Settings > Sound.

Call apps record through voice processing, which ducks other apps' output and cancels what
the input device itself plays back. So the daemon hands the call's audio to the driver through
shared memory (`mico-mic-driver/src/shared.rs`) and keeps Mico Mic's output silent; the
loopback only carries audio when the daemon is not running. `e2e.sh` prints both recordings:
the voice-processing one going quiet is this problem coming back.

**Windows** is checked by GitHub Actions (`.github/workflows/windows.yml`, on every push that
touches the code), on x64 Windows Server 2025 and native ARM64 Windows 11 runners:

| Job | What |
|---|---|
| `check` | clippy and every test of the workspace on Windows |
| `devices` | runs the USB device proof, records a clip from Mico Mic, checks the player's actual Windows output overrides before and after Only to Mico, and verifies that Mico reports and recovers a detached endpoint |
| `package` | installs Mico and usbip-win2 silently, records a clip from the installed Mico Mic under a temporary standard account, verifies uninstall removes the sign-in entry, and uploads the tested installer and checksum |

A push runs all three, and so does `build-release.yml` when it packages a release: the
release publishes only once `check` and `devices` pass too.

The runners have no microphone or speakers, so a real mic, headphones, plugin windows and the
installer's screens are checked by hand on a PC. `MICO_WINDOWS_E2E=1` runs the end-to-end
tests on any Windows machine with usbip-win2 (they attach Mico's device to it).
`cargo run -p mico-usbip-mic --example serve` serves the device alone, for trying a USB/IP
client by hand (Linux's own: `vhci-hcd` and `usbip attach -r 127.0.0.1 -b 1-1`, as root; it
shows up as a sound card while attached).

What the tests cover, cheapest first:

| Where | What | Needs |
|---|---|---|
| `crates/mico-core/tests` | engine: unit, property (block-size invariance, limiter), golden audio (`MICO_BLESS=1` regenerates) | nothing |
| `crates/mico-soundboard/tests` | soundboard against a real engine: import, load, play, boards, rename, remove | nothing |
| `crates/mico-fx-host/tests`, `crates/mico-fx/tests` | plugin formats, effects chain, bridge, crash/hang recovery | nothing (builds test plugins) |
| `crates/mico-daemon/tests/pipewire.rs` | the real daemon against a **private** PipeWire with a fake mic | PipeWire tools (`pipewire`, `wireplumber`, `pw-cat`); skipped otherwise |
| `crates/mico-gui/tests/ui.rs` | the window against a mock daemon (fast, every widget) | nothing |
| `crates/mico-gui/tests/e2e.rs` | **end to end**: the real window, driven through AccessKit (clicks, typing, a file drop), against the real `micod` on a private PipeWire: import and play a clip (checked in the audio on Mico Mic), add effects through the picker (checked in the daemon) | PipeWire tools; the LSP part needs `fetch-test-plugins.sh` |
| `crates/mico-daemon/tests/browser.rs` | Chrome captures Mico Mic as Meet would | `npm install` in `e2e/browser` |
| `*/tests/rnnoise.rs`, `rnnoise_*` and `lsp_*` in `pipewire.rs` | real third-party plugins (RNNoise; LSP's 198-plugin CLAP bundle) | `sh scripts/fetch-test-plugins.sh` |
| `crates/mico-cli/tests/documented_commands.rs` | every `mico …` line in the docs still parses | nothing |

`--features mico-daemon/rt-check` aborts on any allocation in an audio callback.
`MICO_BIN_DIR` runs the end-to-end tests against other binaries (for example an installed
package) instead of building them.

### Streamed soundboard verification

`cargo test -p mico-clip --test import -- --ignored` imports a full hour of audio,
then verifies that two instances stream from different positions. It needs roughly
750 MB of temporary storage. The ordinary suite also tests the same read pattern
with a sparse PCM cache. `streamed_playback_instances_keep_independent_transport`
uses a private PipeWire stack and tests reconnect, seek, pause, resume, loop, gain,
boards and stop. Set `MICO_CLI_BIN` to the absolute path of a debug `mico` binary
to verify the CLI listing and transport commands on that same private stack.

CLI playback controls use the instance IDs from `mico playing`. A plain `mico stop`
retains the existing stop-all behavior.

```sh
mico playing
mico transport 1 pause
mico transport 1 seek 315.5
mico transport 1 loop on
mico transport 1 gain -8
mico transport 1 resume
mico transport 1 stop
mico cancel-import "Long clip"
```

### End to end first

A feature is done when it works end to end: the real binaries (debug build), the real
window, real plugins, on a private PipeWire. Unit tests and the mock-daemon UI tests are
not enough; two bugs found by the plugin survey (a scanner deadlock on big plugin bundles, and
a plugin list too long for the protocol) passed every one of them. When something cannot be
tested end to end yet, add what the tests are missing (to `mico-testkit`) rather than skipping
it.

In the window tests (`crates/mico-gui/tests/e2e.rs`):

- find widgets the way a screen reader does (role and label), and type into fields rather
  than setting the app's state;
- call `settle` before a click: a click is three frames, and the window takes in what the
  daemon sent before each frame, so a layout change in between moves the target;
- check the result where it matters (the daemon's state, the audio on Mico Mic), not only
  on screen.
`MICO_KEEP_STACK=1` keeps a private stack's folder (logs, recordings) for inspection.

## Testing on your real audio session

The automated tests never touch it. To try a build for real:

```sh
cargo build --release
target/release/mico daemon start
target/release/mico doctor
target/release/mico debug record --secs 5     # what the call hears
target/release/mico daemon stop
```

Leave the session as you found it: remove effects or settings you added for the test, stop
only processes you started (by PID; `crates/mico-testkit/tests/repo_rules.rs` rejects
killing by name), and never restart PipeWire or WirePlumber.

## Adding a tested third-party plugin

1. Add the pinned download (URL and sha256) to `scripts/fetch-test-plugins.sh`.
2. Inspect it before loading: `ldd`, `nm -D`, and the `.ttl` files for LV2 (required features,
   port types, `patch:writable` parameters).
3. Copy `crates/mico-fx-host/tests/rnnoise.rs`: measure delay, effect, speech kept and CPU
   with `offline::process`; skip when not fetched.
4. Add a live test next to `rnnoise_lv2_denoises_the_live_mic` in `pipewire.rs`.
5. Add a row to *Tested plugins* in `docs/plugins.md`.

If it does not load as-is, the scan says why (`mico-fx-host --scan`, or
`mico plugins --all`). Add the missing host feature in `crates/mico-fx-host/src/` rather than
patching the plugin.

## Bundled effects

See [plugin development](../plugins/README.md).

Include the exact reference from `mico plugins --json` and the compatibility test result
for the build you reviewed. Presets use stable keys and native values from `mico fx --json`.
Run compatibility checks on an isolated test machine or runner.

### Local builds

```sh
cargo xtask build plugins target/mico-plugins
cargo xtask build app target/mico-build --release
```

Omit `--release` for debug binaries. The `app` build puts the CLI, GUI, daemon, and host
beside the bundled `plugins/` directory. Both build modes emit `SHA256SUMS`.

Run `sh scripts/package-linux.sh` on Linux x86-64 to build the portable tarball, Debian
package, RPM and release checksums in `dist/`. Alongside the Rust build dependencies, the
script uses curl, GNU binutils, tar, dpkg-deb, bsdtar, desktop-file-validate, envsubst and jq. It
fetches a checksum-pinned nFPM executable into a temporary directory. For an offline build
set `NFPM` to an existing copy of nFPM 2.43.4. The script extracts all three packages,
validates their payloads, launches the packaged CLI, and loads the bundled CLAP in the
plugin scanner. To check a downloaded release, put the three packages and its `SHA256SUMS`
together and run `sha256sum -c SHA256SUMS`.

Run `sh scripts/package-macos.sh` on a Mac with Xcode command line tools and Python 3.11+.
It builds `dist/mico-macos-<version>.dmg` with a Finder layout generated by dmgbuild in a
temporary virtual environment. Drag Mico into Applications. On first launch or a driver
version mismatch, Mico opens its bundled driver installer. The hidden full package at
the volume root supports Terminal and older updaters. Both paths install the driver in
`/Library/Audio/Plug-Ins/HAL`, restart Core Audio and open Mico. `Mico.app`
needs nothing else: lilv is built from pinned sources into `Contents/Frameworks`
(`scripts/macos/build-lilv.sh`, cached in `dist/.cache`) and RNNoise's pinned LADSPA build sits
beside Mico's own effects. It signs ad hoc unless `MICO_SIGN_IDENTITY` /
`MICO_INSTALLER_IDENTITY` name Developer ID identities, notarizes with `MICO_NOTARY_PROFILE`,
then unpacks the installer from the image, runs the CLI and scans the bundled plugins.

GitHub Actions builds Linux on Debian 12 (`.github/workflows/linux.yml`), macOS on a macOS 15
runner (`macos.yml`) and Windows on x64 Windows Server 2025 and ARM64 Windows 11
(`windows.yml`). Those three files only produce artifacts; `build-release.yml` decides when a
release is built and is the one that publishes it. A release comes from a version tag:
pushing one (for example `v0.2.0`), or dispatching `build-release.yml` by hand, which tags
the commit it runs on with the workspace version through the GitHub API. Either way the
version has to be higher than every tag already in the repository and to match
`[workspace.package] version` in `Cargo.toml`; when it is not, the run stops and names the
current version instead of building anything. The GitHub Release is published after the
catalog, packaging and Windows checks pass. Dispatching one of the three OS files on its own
builds its artifacts and publishes nothing. Each GitHub Release includes the Linux, macOS, and
tested Windows installers along with their checksums as assets. Stable filenames keep the
website's latest-release links intact.

## Website

`site/` is a static Astro site; see [`site/README.md`](../site/README.md). It builds plugin pages
from `plugins/` and serves the install scripts from `scripts/install/`.

```sh
cargo xtask showcase      # render the native films (Linux, see site/MEDIA.md)
npm --prefix site ci
npm --prefix site run dev      # reloads on edits to plugins/ too
npm --prefix site run check
npm --prefix site run build
```

`.github/workflows/site.yml` builds every change and deploys to the Cloudflare Pages
project `mico` (https://mico.paoloose.site) with wrangler on pushes to main; it needs the
repository secret `CLOUDFLARE_API_TOKEN`. The movie renderer and required tools are documented in [`site/MEDIA.md`](../site/MEDIA.md).

## Debugging

- `MICO_TOUR=1` opens the first-run tour for one launch, including on existing profiles.
- `mico doctor`, `mico logs -f`, `mico debug level debug`; `MICO_LOG=debug` from the start.
- `mico-fx-host --process …` runs a plugin without the daemon.
- `cargo run -p mico-gui --example preview [MODE[,MODE…]]` shows the window with made-up data
  (no daemon): `live`, `muted`, `off`, `nofx`, `apps`, `meter`
  (`scope`, `spectrum`, `spectrogram`, `stereo` for its other views), `stale` (daemon mismatch), `keys`, `adder`, `lfo`, `player`, `spawn`, `board`, `settings`,
  `session`, `inspector`, `editor` (see the example's header). Patch edits go to a fake daemon
  in memory. Screenshots in a private session
  from `scripts/desktop-session.sh` (`MICO_SCREEN=1280x800` for the laptop size) with
  `import -window root`.

### Desktop updates

Build and run the Linux upgrade smoke test in a disposable X11 display.
It requires OpenSSL 3, Python 3, flock, Xvfb, xauth, xdotool, xprop, ImageMagick and desktop-file-utils. No
system package is installed. The debug GUI runs against a fake release,
CLI and daemon in a temporary home. The test checks a bad checksum, command
reinstallation and the in-app button. The replacement executable records
its launch. The fixture withholds status, reports one listener and then clears
it. See `target/update-offer.png`, `target/update-progress.png` and
`target/update-waiting.png`. The fixture uses a disposable Ed25519 key.
Only debug builds read `MICO_TEST_UPDATE_PUBLIC_KEY` at runtime. The separate
recovery test covers lock contention, shutdown refusal, early crash and health.
Both run in the portable updates workflow. The gate skips the graphical test
when its desktop dependencies are missing.

```sh
sh scripts/test-update-recovery.sh
cargo build -p mico-gui
xvfb-run -a -s '-screen 0 1360x900x24' sh scripts/test-updates.sh
```

The updater queries the public GitHub latest-release endpoint once per desktop
launch. A stable tag must have the form `vX.Y.Z` and include an asset with a
SHA-256 digest for the detected installation. Downloads use the selected tag,
never a moving latest URL. The desktop verifies a detached Ed25519 signature
on the release identity before fetching the package, then checks its digest.
The separate shell installers still verify checksums only.
Linux system installs use pkexec with apt-get, dnf or zypper. Without a
working graphical authorization agent, use the normal command-line installer.
Test Windows Setup and the macOS package on their native systems with a
previous release running, both idle and with an unsaved recording.

#### Signing desktop updates

Release builds embed the GitHub Actions variable `MICO_UPDATE_PUBLIC_KEY`
(64 lowercase hexadecimal characters). Only the release signing step needs
the private key, stored as the multiline GitHub Actions secret
`MICO_UPDATE_PRIVATE_KEY`. Provision it from an owner-controlled machine
with OpenSSL 3 and the GitHub CLI. Back up the private key securely outside
the repository. Never commit it or put it in a build artifact.

```sh
umask 077
# Run in a new, private directory outside the checkout.
openssl genpkey -algorithm ED25519 -out update-key.pem
public=$(openssl pkey -in update-key.pem -pubout -outform DER | tail -c 32 | od -An -tx1 -v | tr -d ' \n')
gh secret set MICO_UPDATE_PRIVATE_KEY -R paoloose/mico < update-key.pem
gh variable set MICO_UPDATE_PUBLIC_KEY -R paoloose/mico --body "$public"
```

`scripts/sign-updates.sh` checks that the key pair matches, then signs the
UTF-8 text `mico-update-v1\nvX.Y.Z\nfilename\nsha256hex\n` for each
supported desktop package. Each adjacent `.sig` file contains 64 raw bytes.
A missing key or invalid signature fails closed. Older desktop versions
continue their existing checksum-only behavior until upgraded. Changing the
public key requires a transition release trusted by existing installations.

#### Previous-release verification

The upgrade workflows install a digest-pinned v0.4.6 baseline and upgrade
to the branch packages. Windows uses x64 and ARM64 runners. Disposable macOS
runners exercise both architectures with the system package installer.
For Linux run `CONTAINER_RUNTIME=podman sh scripts/test-linux-packages.sh dist`
after building packages. This installs DEB and RPM files inside disposable
containers, then tests the portable installer under a temporary prefix.
The script expects branch packages with the version in Cargo.toml. Native
interactive cancellation and elevation prompts still need manual checks.
