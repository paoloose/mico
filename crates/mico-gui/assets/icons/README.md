# Phosphor icons

These are 64 × 64 alpha masks from the local icons-for-agents Phosphor collection. Controls use
the filled set (`phosphor/assets/fill/<name>-fill.svg`); Power, Fit, Info, Plus, Close, Muted, the playback device icons and the disclosure carets use the regular outline set
(`phosphor/assets/regular/<name>.svg`) to keep those utility actions visually quiet. The desktop
app tints them at draw time. Cable removal uses the regular outline `trash` icon instead of the general
close icon.
See LICENSE for attribution and terms.

To regenerate a mask from an upstream SVG:

```sh
sed 's/currentColor/white/; s/viewBox=/width="256" height="256" viewBox=/' source.svg |
  magick -background none svg:- -resize 64x64 PNG32:icon.png
```
