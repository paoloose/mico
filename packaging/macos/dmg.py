# Finder layout in points. dmgbuild writes .DS_Store without launching Finder in CI.
import os

root = defines["root"]
files = [defines["app"], os.path.join(root, "Install Mico.pkg"), os.path.join(root, "Read me.txt")]
symlinks = {"Applications": "/Applications"}
# Keep the full installer at its original path for existing clients.
hide = ["Install Mico.pkg"]
background = os.path.join(root, "Mico.tiff")
icon = os.path.join(defines["app"], "Contents/Resources/mico.icns")
window_rect = ((140, 120), (768, 544))
icon_size = 90
text_size = 14
icon_locations = {"Mico.app": (192, 174), "Applications": (576, 174), "Read me.txt": (384, 318)}
format = "UDZO"
