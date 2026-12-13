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

## Work on a shot

```sh
cargo xtask showcase --scene voice --preview
cargo xtask showcase --scene hero --frame 400
cargo xtask showcase --scene board
```

Previews and zero-based frame captures go to `target/showcase/`. The last
command updates both production sizes for one scene. The website uses hero,
voice, board, apps and creative. Use meter for a standalone scope, window for
the full preview or record for the unreleased review player. These three
development scenes always write to the preview directory.

Edit `crates/mico-showcase/src/film.rs`. The clock runs at a fixed 60 Hz.
Use Shot::reveal with a graph node ID, coordinates relative to the camera
and a start time in seconds. Shot::connect draws the existing canvas cable
between the named ports. Overlap times to run actions together. Film::width
controls the field of view. Set positions for both aspect ratios.
The renderer accepts --transparent for raw premultiplied RGBA output
(bottom row first). The published films use an opaque canvas.

The preview daemon supplies synthetic data. Plugin controls, waveforms and
call settings are illustrative. Never use these meters as measured results.
Review the opening, connections, poster and loop in both layouts. The frame
numbers in scripts/showcase.py select the posters. When adding a published
scene, include it in site/check-films.mjs and the homepage.

## Browser smoke test

After the production build, run `npm --prefix site run preview`. With the browser
test dependencies installed (`npm --prefix e2e/browser ci`), run
`MICO_BROWSER_PATH=/usr/bin/brave-browser node e2e/browser/showcase.mjs`.
Pass the preview URL as the first argument when it uses a different port.
This checks reduced motion, video playback, offscreen suspension, responsive
sources and page widths. Desktop and phone screenshots go in `target/showcase/`.
