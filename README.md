# Mico the Micophone

A virtual microphone for Linux, Windows and macOS that mixes **your real mic** with **soundboard clips**.
Pick **"Mico Mic"** as your microphone in Google Meet, Discord, Zoom, OBS or any other app.
The people on the call hear your voice plus any clip you trigger, and you can hear the clips in
your own headphones too.

```
 your mic ──┐
            ├──► Mico Mic ──► Meet / Discord / Zoom / OBS
 clips ─────┤
            └──► your headphones (clips only, optional)
```

## Quick start

Download the [latest Linux release](https://github.com/paoloose/mico-the-micophone/releases/latest) for x86-64. You need a desktop running PipeWire.
Or install it with one line, which picks the right package and checks its checksum:

```sh
curl -fsSL https://raw.githubusercontent.com/paoloose/mico-the-micophone/main/scripts/install/install.sh | sh
```

| Format | Install and launch |
|---|---|
| [Debian / Ubuntu](https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-linux-amd64.deb) | `sudo apt install ./mico-linux-amd64.deb`, then open **Mico** from your applications |
| [Fedora / RPM](https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-linux-x86_64.rpm) | `sudo dnf install ./mico-linux-x86_64.rpm`, then open **Mico** from your applications |
| [Portable tarball](https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-linux-x86_64.tar.gz) | `tar -xzf mico-linux-x86_64.tar.gz`, then `./mico/mico-gui` |

Published binaries are built on Debian 12 (glibc 2.36). The portable directory also contains
the CLI, helpers, bundled effects and file checksums. Keep its contents together. The native
packages put both `mico` and `mico-gui` on your PATH. To build from source, see [Building](#building).

**macOS (preview, Apple silicon and Intel)**: [Download the disk image](https://github.com/paoloose/mico-the-micophone/releases/latest/download/mico-macos.dmg).
Drag **Mico** to **Applications**, open it there and install the Mico Mic driver when prompted. If Apple can’t verify it, click
**Done**. In **System Settings → Privacy & Security**, scroll down to the warning for **“Mico”** or **“Install Mico.pkg” was blocked to protect your Mac**.
Click **Open Anyway** and confirm. If that fails, use the Terminal command above.
Both methods install the virtual microphone driver, require an administrator password and
briefly interrupt audio. Allow microphone access when Mico opens.

To uninstall, remove `/Applications/Mico.app` and `/Library/Audio/Plug-Ins/HAL/Mico Mic.driver`,
then restart your Mac. Settings and clips stay in `~/Library/Application Support/mico`.

**Windows (preview, Windows 11)**: open the Windows section of the
[latest release](https://github.com/paoloose/mico-the-micophone/releases/latest). Run the x64 or ARM64 installer for your PC.
It installs Mico and, if needed, the free
[usbip-win2](https://github.com/vadimgrn/usbip-win2) driver package, which Microsoft signed:
Mico Mic appears as a USB microphone, with no driver of Mico's own and nothing to turn off in
Windows' security settings. Installing needs an administrator once, and USB devices pause for
a moment while the driver installs. Windows may warn about or block the unsigned preview
installer, depending on the PC's security settings.

Then open Google Meet or Discord, go to the audio settings and choose **Mico Mic** as the
microphone.

### Updates

Official desktop installs check GitHub for a newer stable version at launch.
Choose **Update and restart** to download the same package format and verify
its SHA-256 and an Ed25519 signature covering the version, filename and
digest before installation. You can cancel during download. **Later** skips
this offer for the session.
Save recordings and finish calls first. System packages may ask for administrator
approval. On macOS, complete the native installer when it opens.

You can also run the installer again. Keep the same prefix for custom Linux
installs. From an extracted Linux archive, run `sh mico/install.sh --local`
to install under `~/.local` with an Applications menu entry. The portable
updater saves the old directory alongside the new one in a hidden
`.mico-upgrade.*/previous` folder. On Linux, portable updates require
`flock`. If the replacement exits with an error during startup, Mico tries
to restore the previous directory and keeps the failed build under `failed`.
A slow but running window is left open. Later upgrades prune older backups
only when their original checksums and file lists still match. Locally
modified and unrecognized backups stay in place. Settings, clips and plugin data remain
in your existing user profile. Close versions that predate update support
before installing the first update.

## Using it

### Your first call

1. Choose a microphone in **Studio**. The meter follows your voice while the Microphone module is enabled. Turn off that module to release the input, or select **None**. **System default** follows device changes.
2. In your call app, select the input named on the **Mico Mic** card. **In use** means an app has opened the device. Watch the output meter to see whether audio is reaching it. The other app can still apply its own mute or noise suppression.
3. Open **Sound Library**. Drop in audio files or a folder. **Only me** plays up to five seconds through your selected playback device, outside the patch. Use headphones to avoid speaker bleed. Clicking the pad itself plays through the destinations shown on the board. The default board goes to both you and the call.

Find the guide under **Settings → Getting started**.

### The window (`mico-gui`)

Opening the window turns Mico on. Click the status at the bottom left for **Session details**, including devices, connection, latency, listeners and warnings.

**Studio** is the starting workspace. Use **Add** to browse installed modules, star favorites or search for a sound by purpose. Select an audio cable and choose **+** to insert an effect. A module’s **Connect to…** menu offers compatible destinations.

**Scene: Default** shows which scene is live. A new scene starts with the microphone, soundboard, Mico Mic, playback and a meter. Choose **Copy current studio** to include the current modules, connections, layout, player selections and board collections. Choose **Rename current** to change the name. Selecting a scene saves your current edits and switches immediately. Finish recording and playback before switching. The main microphone and playback device choices stay global.

**Studio Mode** opens a mixer in a separate window. Select a channel to edit its controls. Drag an effect or use its arrows to change the order on a single audio path. Use Studio for branches. Drag favorite pads to reorder them above the shared playback controls for Soundboards and Players. **Mute voice** stops your microphone. **Mute output** on Mico Mic silences the call mix while local playback can continue. Add **Output** modules for other speakers or headphones. Each starts with **None** selected.

New profiles open in Studio. Mico remembers the last workspace and board. Closing Settings does not change the saved workspace.

If you upgrade while Mico is running, the window checks the daemon’s protocol before
showing controls. Choose **Restart audio server** when you are ready to interrupt audio.
For a headless daemon, run `mico daemon restart` instead.

Choose **Record → Record Mico Mic** to hear your call mix before call-app processing.
For another source, select it in **Record** or choose **••• → Record output** on the module.
Pause, resume or stop from the timer strip on that module. Paused time is excluded from
the take. Choose **Mico Mic** for the final call mix. Click **Stop**
to listen through the playback device, pause or seek on the waveform. Mico stores the take in a temporary file until you discard it or close the window. Available storage determines the duration. Save before closing the window. **Save as…** opens the file picker with a suggested .wav name. Mico remembers the last successful folder. You can then add the file to the soundboard.

Click **ⓘ** beside the listener count on Mico Mic to see the apps the system identifies.
Resize patch cards using the right or bottom edge or the corner. Double-click a handle
to reset it. The Stereo meter magnifies quiet signals automatically without changing
the audio level. The Spectrum view shows both channels from 20 Hz to 20 kHz.

**Studio** is where sound goes. Every box is a *module*, and cables carry audio from an
output dot to an input socket. Ports move to face their connections as you rearrange
the modules. A fresh profile has three cables. Older patches keep their cable levels as visible Gain modules.

```
Microphone ──▶ Mico Mic
Soundboard ──▶ Mico Mic
Soundboard ──▶ Playback
```

Try these routes.

- *Hear yourself*: connect **Microphone → Playback**.
- *Clips only you hear*: add a second **Soundboard** and connect it only to **Playback**.
  Select it under **Play through** in the Sound Library.
- *Quieter clips in the call*: select the **Soundboard → Mico Mic** cable, choose **+**,
  place a **Gain** module and lower its level. Your monitoring volume stays the same.
- *Share an app*: add its **Application** module and connect it to **Mico Mic**.

An output can feed multiple inputs. The **Adder**, a small round **+**, groups cables
into one. Connect several cables into it and take one out. Each module has its controls inside (device, level,
meter, plugin parameters), a light in its title bar that turns it on or off (off silences a
source, Mixer or output and lets sound pass unchanged through an effect, Vocoder, Gain or
Pan), a caret to collapse it, and a **•••** menu to rename, duplicate, put it on a cable,
disconnect, delete, or open its own view or editor.

**Add** a module from the **Add** button, by right-clicking empty space, or by just typing. The
list covers inputs, soundboards, every installed plugin (as many instances as you like),
utilities (**Adder**, **Mixer** with a meter per input, **Gain**, **Pan**, **Meter**, **Note**, **Vocoder**, **LFO**,
**Envelope Follower**) and outputs. The module follows your pointer until you click or
press **Enter** to place it. Move to the edge of the canvas to pan while placing it.
Move over a compatible cable to preview insertion, or start
from **+** on a cable to keep it attached while placing the module. **Esc** cancels.
Drop a new cable on empty space to choose a compatible module for its free end.

A **Meter** offers five views. Choose **Levels** (a bar, its recent history and
the numbers), **Scope** (the waveform, held still on a steady tone), **Spectrum** (the level
from 20 Hz to 20 kHz with peak marks), **Spectrogram** (about six seconds of frequency
history, newest on the right, with brighter colors for louder sounds) or **Stereo**
(a vectorscope, where mono is a vertical
line, with the left/right correlation and levels). Switching views never touches the sound.

**Instruments** (VST3, CLAP and LV2 plugins that play notes) are Sources. Add a **Keyboard** and
connect its square notes output to an instrument's square notes input. Notes cables are dashed. Then
click its keys, or select it and play on your computer keyboard (A W S E D F T G Y H U J K O
L; Z / X change the octave). Several notes play at once.

An **LFO** or **Envelope Follower** moves one plugin control: pick the plugin and the control
in the module (the module you hover in the list is ringed on the canvas), then the range it
moves over (**From**, **To**). The LFO sweeps it at its **Rate**, shape, **Phase** and
**Skew**; the Follower follows the level of the sound cabled into it, with its **Attack** and
**Release**. The curve shows one cycle and where it is now: drag the To or From line, drag
the white point sideways to skew the wave, Shift+drag to shift its phase. A dotted line shows
the module it moves, and the control itself is locked there ("moved by LFO") and shows the
moving value; turned off, the control goes back to its own value.

Drag from a port onto a compatible module or jack to connect it. You can also click the
port, then the destination. Incompatible modules dim. Drag from an output to create
another connection. Pull a connected input to move its cable, or drop it back on the
original module to keep the connection. A Meter adds its connected inputs together.
Use the Meter’s source dropdown to select or deselect signals. A dotted line shows each source.
Choose Mico Mic or a playback output to inspect its mix after gain and before limiting.
Select a cable to reveal its fixed controls. Click the trash icon
to remove it, or right-click a port to disconnect all cables on that side of the port.
Move an unconnected effect over a cable to see the new route before dropping it.
Changes apply live. **Ctrl+Z** undoes and **Ctrl+Y** (or **Ctrl+Shift+Z**) redoes
both wiring and moves. Repeated arrow-key moves in quick succession form one undo step.

| On the patch | |
|---|---|
| Pan | middle-drag, or hold **Space** and drag |
| Zoom | **Ctrl**+scroll or the bottom-right zoom buttons |
| Show everything | **Home** |
| Go somewhere | click or drag on the minimap (bottom right, while modules are out of view) |
| Select several | drag a box on empty space; **Shift** adds to the selection |
| Move selected | drag, or arrows (**Shift** for bigger steps) |
| Resize | drag the grip in the corner of a plugin, Meter, Note or Vocoder module; double-click it for the usual width |
| Copy / cut / paste selection | **Ctrl+C**, **Ctrl+X**, **Ctrl+V** (Command on macOS). Copies settings, sizes and internal cables within this window. Device endpoints stay in place. |
| Duplicate / delete | **Ctrl+D**, or **Alt**+drag to carry a copy / **Delete** |
| Value bars | drag horizontally, moving away vertically for finer steps (**Shift** for extra precision), double-click or **Enter** to type a value, **Ctrl**+click to reset, arrows when focused |

Choose **Settings → Appearance → Color theme** for Mico, Classic (the original gold palette) or Glacier.
The top-level `theme` key in `desktop.toml` accepts `"mico"`, `"classic"` or `"glacier"`.
This file sits next to `config.toml` and also stores module positions, sizes, collapsed modules and the view.

**Sound Library** brings your sounds together. Use **Add sounds** to choose files or drop a folder to browse it. You can also drop files onto the window. Mico reads M4A and extracts audio from supported videos into a local copy. Some codecs require FFmpeg.

Organize sounds in **collections**. Drag a pad to another pad to reorder it or to a collection header to move it. Click a header to fold its pads. Use the star instead of dragging to include a pad in **Favorites** without moving it. Each **Soundboard** module can display a different collection. A library pad plays through the selected Soundboard, so keep at least one in your patch. **Only me** lets you audition sounds on the selected playback device without sending them to Mico Mic.

Use a **Player** for a backing track. Search across collections, select a sound and click the waveform to set its starting point silently. Choose Loop before pressing Play to repeat the track. Stop returns to the cue. Click the stop icon again to reset it. **Start paused** queues new Soundboard pads until you resume them. It does not affect Players.

**Settings** groups controls by task.

- **Audio** controls the microphone channel, tempo and time signature.
- **Plugins** lists installed plugins, scanned folders, **Rescan** and scan problems.
- **Appearance** resets the studio layout without changing your connections.
- **Session** shows devices, latency, listening apps, warnings, diagnostics and logs.

An **Application** module goes silent when its app stops playing and reconnects when it
starts again; the app keeps playing through its normal output too, unless you check **Only
to Mico**: then you no longer hear it in your speakers or headphones, and it plays only into
Mico. Unchecked, or when Mico stops (even if it crashes), the app plays normally again. Mico
prefers the saved window or stream title when the app publishes one.

On macOS (14.2 or later) Mico records apps through Core Audio process taps; the first time,
macOS asks to allow Mico to record **System Audio** (Privacy & Security). An app counts with
its helpers (a browser's tabs play from helper processes), and is listed while it plays.

On Windows Mico records entire apps, including browser tabs and helper processes with process loopback (Windows build
20348 or later). An enabled Application module meters audio even without cables. **Only to Mico** sends the app to **Speakers (Mico)** even when disconnected. Connect it to Headphones to listen, or uncheck the box to restore normal playback. Turn off the module to stop capture.
Mico restores the app's Windows Volume Mixer settings when capture stops or you uncheck the
option. After a crash, Mico retries restoration when it next sees the app.

**Turning it off.** Use **Turn off** in the bottom-right corner to stop the session for all windows.
When the window started Mico, closing the last window also stops it after a short reconnect grace period.
A daemon started separately from the terminal stays running. On macOS the installed driver
stays on disk and requests that the idle device be hidden.
If a call is using Mico Mic when you close the window, Mico asks first and lets you
*keep it running* in the background instead. From a terminal: `mico daemon stop`.

### Effects

**Add** a plugin on the Patch and put it on the **Microphone → Mico Mic** cable (drop it
on the cable, or **•••** → **Put on a cable**) to process your voice before it reaches the call. Try **Voice Tweaker** for a deeper voice, scale-aware tuning, harmonies and reverb. See the [Voice Tweaker controls](plugins/mico-voice/README.md).

Mico ships **Input Sensitivity**, a voice gate like Discord's: drag the threshold on the
level bar so your voice is green and the background noise stays yellow (silenced). Watch the live meter as you speak.

Mico also includes **Noise Suppression** (RNNoise and DeepFilterNet), **Mico Compressor**,
**Mico Equalizer** and **Mico Delay**. They run offline. Open **Settings → Plugins**
to add your own CLAP, VST3, LV2 or LADSPA effects and instruments.
See the [effects guide](docs/plugins.md) and [credits](plugins/CREDITS.md).

### The command line (`mico`)

```sh
mico import file1.mp3 file2.wav      # add clips (copied into the library)
mico list                            # list clips
mico play airhorn                    # play by name, id or unique prefix ("air")
mico stop                            # stop all clips (or: mico stop airhorn)
mico playing                         # sounds playing now, with their IDs
mico transport 3 fade 2              # fade one of them out over 2 s (also: pause, seek…)
mico mute mic                        # toggle mic mute (also: on / off; clips; monitor)
mico level clips -6                  # clip volume in the call, in dB
mico level                           # show all levels
mico devices                         # list microphones and outputs
mico mic <device-name>               # choose the real mic ("default" or "none" also work)
mico monitor <device-name>           # where you hear clips
mico set airhorn --gain -3 --board board-private --retrigger toggle
mico node                            # the patch: nodes, levels and cables
mico node set board --gain -6        # a node's level in dB (also: on / off; --pan, --name)
mico status                          # what's going on
mico settings --mic-open always      # keep the input open even when running headless
mico settings --tempo 90 --meter 3/4 # the clock tempo-synced plugins follow
mico plugins                         # installed effect plugins
mico fx add "Input Sensitivity"      # add an effect (mico fx: list them with their controls)
mico fx set input-sensitivity threshold -45
mico doctor                          # diagnose problems
mico daemon start|stop|restart
```

Add `--json` to any command for machine-readable output.

### Keyboard shortcuts

Global shortcuts inside Mico are not implemented yet. Until then, bind keys in your desktop's
keyboard settings (GNOME, KDE, Hyprland, sway…) to commands like:

```sh
mico play airhorn
mico stop
mico mute mic
```

`mico` starts Mico if it isn't running and returns in a few milliseconds.

## Tips

- **Use wired headphones for monitoring.** Bluetooth adds about 150–250 ms of delay, so you
  hear clips later than the call does. Mico shows a warning when the monitor is Bluetooth.
- **Discord**: if clips sound choppy or get cut, set *Noise Suppression* (Krisp) to *Standard*
  or off; it treats sound effects as noise.
- **OBS**: capture *either* desktop audio *or* Mico Mic. Capturing both records clips twice.
- **App audio missing from a call while soundboard clips work?** Check the Application
  meter and the Mico Mic meter while the app plays. If both move, compare a local
  `mico debug record --secs 5` recording with the call. A browser can treat its own
  playback as echo and remove it from the microphone signal. With headphones on,
  try turning off echo cancellation and noise suppression in the receiving app,
  or play the source in a different browser. **Only to Mico** controls local playback.
- Mico never becomes your system default microphone on its own, and it only opens your real
  mic while some app is actually recording Mico Mic.

## Troubleshooting

```sh
mico doctor                  # a checklist: sound server, mics, headphones, plugins, effects
mico logs -f                 # the daemon's log (~/.local/state/mico/micod.log)
mico debug level debug       # log more while it runs (error, warn, info, debug, trace)
mico debug record --secs 5   # record Mico Mic before the call app processes it
mico doctor --report         # everything above in one file, to attach to a bug report
```

The window has the same in **Session details** (click the status at the bottom; checklist, log level, open log,
copy report). Set `MICO_LOG=debug` before starting `micod` to log more from the start.

- **"No real-time priority" for effects**: Mico asks rtkit (like PipeWire does); if that fails,
  allow real-time priority for your user (for example by joining the `pipewire` or `audio`
  group). Without it, effects may crackle when the computer is very busy.
- **A short silence when a call starts** can occur when running headless with on-demand capture. Use `mico settings --mic-open always` to keep the input active while its module is enabled.

## What works

| | |
|---|---|
| PipeWire backend (virtual mic, mic capture, headphone monitor) | ✅ |
| Soundboard: import, play, stop, per-clip volume / board / retrigger | ✅ |
| Loudness normalisation of clips, output limiter (no clipping) | ✅ |
| Survives mic unplug/replug and PipeWire restarts | ✅ |
| CLI (`mico`) and window (`mico-gui`) | ✅ |
| Verified in Chrome via automated test (raw, Meet-style processing, WebRTC) | ✅ |
| PulseAudio-only systems (e.g. stock Ubuntu 22.04) | ⏳ planned |
| Global shortcuts inside the app | ⏳ planned |
| macOS: Core Audio backend, Mico Mic driver, `.dmg` (Apple silicon and Intel, app capture on macOS 14.2+) | 🧪 preview |
| Windows: WASAPI backend, Mico Mic over usbip-win2, app capture, Only to Mico, installer, CLAP / VST3 / LV2 / LADSPA (tested on Windows CI; not yet on a PC) | 🧪 preview |
| Linux x86-64 release packages (.deb, .rpm, portable tar.gz) | ✅ |
| Effects: Input Sensitivity gate, any CLAP / LV2 / LADSPA plugin, crash-isolated | ✅ |

## Building

You need Rust (the exact version is pinned in `rust-toolchain.toml` and installed automatically
by rustup), plus the PipeWire development files. **Install these first**: without them the build
stops with `The system library libpipewire-0.3 required by crate libspa-sys was not found`.

```sh
# Debian / Ubuntu
sudo apt install libpipewire-0.3-dev libclang-dev pkg-config
# Fedora
sudo dnf install pipewire-devel clang-devel pkgconf-pkg-config
# Arch
sudo pacman -S pipewire clang pkgconf
```

```sh
cargo build --release
```

Binaries end up in `target/release/`: `mico-gui`, `mico`, `micod`, `micod-pipewire`,
`mico-fx-host` and the Input Sensitivity plugin (`libmico_input_sensitivity.so`). Keep them in
the same directory: `micod` looks for its helpers next to itself. LV2 support uses `liblilv`
at run time if it is installed (no build dependency).

**macOS (preview)**: Use Rust and the Xcode command line tools
(`xcode-select --install`); `cargo build --release` builds `micod-coreaudio` instead of
`micod-pipewire`, and the Mico Mic driver (`libmico_mic_driver.dylib`). The driver only works
inside its bundle: `sh scripts/package-macos.sh` uses Python 3.11+ to lay out the `.dmg`.
Mico.app includes the driver installer. The app ships lilv, so LV2 plugins need no Homebrew.

**Windows (preview)**: Rust with the MSVC toolchain (Visual Studio Build Tools) is enough;
`cargo build --release` builds `micod-wasapi`. Mico Mic needs usbip-win2 installed. On Windows
`powershell scripts/package-windows.ps1` makes the installer (it needs Inno Setup 6). From
Linux, `sh scripts/check-windows.sh` lints the whole workspace for Windows.

**No sudo?** On Debian-based systems, `. scripts/devroot-env.sh` downloads the PipeWire headers
into `target/devroot` and sets up the environment for the current shell only (run it again in
every new terminal), so `cargo build` works without installing anything system-wide.

## Testing

```sh
sh scripts/check.sh
```

Every test runs against a *private* PipeWire with fake devices; your audio session is never
touched. See [docs/development.md](docs/development.md) for what is tested, the optional
real-plugin tests, and debugging.

## How it works

`micod` (the daemon) creates the **Mico Mic** source in PipeWire. Its audio callback runs the
mixing engine: it takes your mic, adds the clips, applies the levels and a safety limiter, and
writes the result. A second output plays the clips to your headphones. The window and the CLI
are thin clients that talk to the daemon over a Unix socket (`$XDG_RUNTIME_DIR/mico/micod.sock`).

| Crate | What it is |
|---|---|
| `mico-core` | real-time mixing engine (no I/O): voices, gains, limiter, effect slots |
| `mico-clip` | decoding, resampling to 48 kHz, loudness measurement |
| `mico-backend`, `mico-backend-pipewire` | sound-server integration |
| `mico-backend-coreaudio`, `mico-mic-driver` | macOS: Core Audio backend and the Mico Mic driver (preview) |
| `mico-backend-wasapi`, `mico-usbip-mic` | Windows: WASAPI backend, and Mico Mic as a USB audio device over USB/IP (preview) |
| `mico-soundboard` | the clip library: import, background loading, play / stop through the engine |
| `mico-daemon` | `micod`: state, settings, socket server |
| `mico-ipc` | the socket protocol (JSON lines) |
| `mico-config` | settings and clip library files |
| `mico-cli`, `mico-gui` | `mico` and `mico-gui` |
| `mico-bridge`, `mico-fx`, `mico-fx-host` | effects: shared-memory protocol, daemon side, plugin host process |
| `mico-clap`, `plugins/` | CLAP framework and bundled effects |
| `site/` | Website (static Astro) |
| `mico-testkit` | private sound servers and signal analysis for tests |

Files:

- settings: `~/.config/mico/config.toml`
- clip library: `~/.local/share/mico/library.toml`, with the clips in
  `~/.local/share/mico/clips/`
- decoded-audio and plugin-scan cache: `~/.cache/mico/` (safe to delete)

On macOS the same files live in `~/Library/Application Support/mico/` and
`~/Library/Caches/mico/`, and the socket in `$TMPDIR/mico/`. On Windows settings live in
`%APPDATA%\mico\`, the clip library and caches in `%LOCALAPPDATA%\mico\`, and the socket in
`%TEMP%\mico\`.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
