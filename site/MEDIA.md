# Native website films

From the repository root on Linux, run

```sh
cargo xtask showcase
```

This requires the workspace Rust toolchain, Python 3.11+, FFmpeg with libx264 and
libwebp, ffprobe, EGL development files and a surfaceless OpenGL driver.
On Debian the graphics and encoding packages are libegl-dev, libegl-mesa0,
libgl1-mesa-dri and ffmpeg. Mesa can use llvmpipe with
`LIBGL_ALWAYS_SOFTWARE=1`. There is no display, microphone or daemon dependency.

The command builds a debug renderer with the opt-in render feature. It writes silent
60 fps MP4s and WebP posters in `site/public/showcase/`, ignored by Git.
The desktop films are 1920×1080. Phones get a separate 864×1080 composition.
The website workflow caches the complete set by source revision inputs.
Local runs reuse outputs with a matching renderer binary and export script.
Run the full command after a partial render before building the site.

## Change the Mico icon

From the root, with ImageMagick 7 installed, run

```sh
sh scripts/update-icon.sh /path/to/new-logo.png
cargo xtask showcase
```

The first command keeps the input at `site/src/assets/brand/mico.png`. It generates
a trimmed mark for the navbar and a square version for the native toolbar,
Linux packaging, macOS icon set, Windows executable and installer, browser icons
and Apple touch icon. Transparent
margins are removed before resizing. A rectangular mark gets transparent padding
in square exports. The second command refreshes the call avatar in the films.
Commit the changed PNGs and ICO alongside any other brand changes. Video files are ignored.

The apps scene embeds [Spotify’s 32 px site icon](https://open.spotifycdn.com/cdn/images/favicon32.b64ecc03.png) from `crates/mico-gui/assets/spotify.png` for a deterministic render. Desktop builds use local icons.

## Work on a shot

```sh
cargo xtask showcase --scene voice --preview
cargo xtask showcase --scene hero --frame 400
cargo xtask showcase --scene board
```

Previews and zero-based frame captures go to `target/showcase/`. The last
command updates both production sizes for one scene. The website uses hero,
voice, board, apps, creative, drop and lfo. The library scene exports one
transparent WebP of the bundled catalog using the desktop library rows. Use meter for a standalone scope, window for
the full preview or record for the unreleased review player. These three
development scenes always write to the preview directory.

Edit `crates/mico-showcase/src/film.rs`. The clock runs at a fixed 60 Hz.
Use Shot::reveal with a graph node ID, coordinates relative to the camera
and a start time in seconds. Shot::connect draws the existing canvas cable
between the named ports. Overlap times to run actions together. Film::width
controls the field of view. Set positions for both aspect ratios.
The renderer accepts --transparent for raw premultiplied RGBA output
(bottom row first). The published films use an opaque canvas.

The browser picker, participant tile and plugin controls are staged. The voice film uses measured
speech, the soundboard uses the desktop starter sounds, and the keyboard drives
a synthesized carrier for the spectrum. This is an illustration of routing,
not a recording of Vital or a live call.

## Refresh the audio measurements

Run `python3 scripts/showcase-audio.py` from the root on x86-64 Linux with
NumPy and FFmpeg installed. Then run `cargo xtask showcase`. Ordinary renders
read the versioned `meters.bin` directly and need no external plugin binaries.

The refresh command uses the checksummed public-domain US House recording
from Wikimedia Commons and plugin builds in `scripts/fetch-test-plugins.sh`.
It decodes a ten-second excerpt at 48 kHz, inserts pauses and seeded background
noise, and runs RNNoise (LADSPA) and LSP Compressor Mono (CLAP) in the offline
host. Cross-correlation aligns the signals for the comparison. The generator
checks noise reduction and crest factor before writing 30 Hz measurements.
It also writes the speech peaks for the homepage skyline to
`site/src/assets/speech-peaks.json`. The cleanup film compares spectrograms at
the same scale throughout, including after the compressor joins the chain.
The input recording and plugin binaries stay under `target/test-plugins/`.

Run `cargo test -p mico-showcase --features render` to check the measured
levels, patch topology and loop framing.

Review the opening, connections, poster and loop in both layouts. The frame
numbers in scripts/showcase.py select the posters. When adding a published
scene, include it in site/check-films.mjs and the homepage.

## Browser smoke test

After the production build, run `npm --prefix site run preview`. With the browser
test dependencies installed (`npm --prefix e2e/browser ci`), run
`MICO_BROWSER_PATH=/usr/bin/brave-browser node e2e/browser/showcase.mjs`.
Pass the preview URL as the first argument when it uses a different port.
This checks reduced motion, automatic chapters, keyboard selection, playback,
offscreen suspension, responsive sources and page widths in both themes. Desktop and phone screenshots go in `target/showcase/`.
