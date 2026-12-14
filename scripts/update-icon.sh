#!/bin/sh
# Replace the source PNG and deploy the trimmed mark and square app icons.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
    echo "Usage: sh scripts/update-icon.sh path/to/logo.png" >&2
    exit 2
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp -- "$1" "$tmp/source.png"
cd "$root"
if [ "$(magick identify -quiet -format '%m' "$tmp/source.png")" != PNG ]; then
    echo "Expected a single PNG image" >&2
    exit 1
fi

# Crop only the transparent margins. A solid or full-bleed background is artwork.
bounds=$(magick "$tmp/source.png" -alpha extract -threshold 0 -bordercolor black -border 1 -format '%@' info:)
case "$bounds" in
    0x*|'') echo "The logo is completely transparent" >&2; exit 1 ;;
esac
magick "$tmp/source.png" -colorspace sRGB -alpha on -bordercolor none -border 1 \
    -crop "$bounds" +repage -strip -resize '256x256>' "PNG32:$tmp/trim.png"
for size in 1024 256 180 64 32; do
    magick "$tmp/source.png" -colorspace sRGB -alpha on -bordercolor none -border 1 \
        -crop "$bounds" +repage -resize "${size}x${size}" -background none -gravity center \
        -extent "${size}x${size}" -strip "PNG32:$tmp/$size.png"
done

magick "$tmp/1024.png" -define icon:auto-resize=256,128,64,48,32,24,16 "$tmp/mico.ico"
# Finish all conversions before touching the previous set.
cp "$tmp/source.png" site/src/assets/brand/mico.png
cp "$tmp/trim.png" site/src/assets/brand/mico-trim.png
cp "$tmp/1024.png" crates/mico-gui/assets/mico-logo.png
cp "$tmp/256.png" packaging/linux/mico.png
cp "$tmp/180.png" site/public/apple-touch-icon.png
cp "$tmp/64.png" site/public/favicon.png
cp "$tmp/32.png" site/public/favicon-32.png
cp "$tmp/mico.ico" packaging/windows/mico.ico
