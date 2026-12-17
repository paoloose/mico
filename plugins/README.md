# Bundled effects

Choose **Add** in Studio and drop an effect on a cable. All six work offline.

| Effect | Starting point |
|---|---|
| [Input Sensitivity](input-sensitivity/) | Silence the room between phrases. |
| Noise Suppression | Start with RNNoise. Select DeepFilterNet for more complex backgrounds. Mix blends in the original signal. |
| [Mico Compressor](mico-compressor/) | Control loud words and laughter. |
| Mico Equalizer | Drag a point to change frequency and gain. Increase Q for a narrower correction. |
| [Voice Tweaker](mico-voice/) | Change pitch, tune notes and add harmony. |
| [Mico Delay](mico-delay/) | Delay a signal to align it with another source. |

## Development

Implement `mico_clap::Plugin` in a workspace crate. Keep plugin and parameter IDs stable.
Add the crate to `xtask/src/build.rs`, the daemon's development plugin list and package checks.
Run `cargo xtask build plugins target/mico-plugins`. See [hosting](../docs/plugins.md)
and [credits](CREDITS.md).
