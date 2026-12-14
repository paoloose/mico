Give a voice a second character, from gentle pitch correction to a low robot or a stack of harmonies.

## Try it

1. Rescan plugins in **Settings → Plugins**. Drop **Quackapella** on the cable from **Microphone** to **Mico Mic**.
2. Turn up **Robot** while speaking. Lower **Formant** for a larger, darker voice, or raise it for a brighter one. **Pitch** moves the notes in semitones.
3. Open the editor for harmonies, vocoder and glitch. To play harmonies, connect a **Keyboard** to the notes input and choose MIDI in the Harmony section.

## Get the CLAP plugin

On macOS, download the [CLAP archive](https://github.com/DuckDSP/quackapella/releases/tag/v0.1.0) and copy the Quackapella bundle to `~/Library/Audio/Plug-Ins/CLAP/`.

On Linux and Windows, the publisher provides source. With Git and a Rust build environment for your system, run these commands in a new directory.

```sh
git clone --depth 1 --branch v0.1.0 https://github.com/DuckDSP/quackapella.git
cd quackapella
cargo build --locked --release -p quack-plugin --no-default-features --features clap
```

- Linux users can copy `target/release/libquack_plugin.so` to `~/.clap/Quackapella.clap`.
- Windows users can copy `target\release\quack_plugin.dll` to `%LOCALAPPDATA%\Programs\Common\CLAP\Quackapella.clap`. The Windows target has been checked from Linux. Native Windows playback still needs testing.

Create the destination folder if needed. The separate Link companion is optional.
