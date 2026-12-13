# NODES mark
The open N uses two connected graph terminals and an open port at each opposite end.
Use the transparent dark/light/monochrome variants for UI and the rounded tile version for the launcher.

The canonical window icon is `nodes-launcher.svg`. The application embeds `nodes-launcher-64.rgba`
(64 × 64 pixels, row-major RGBA8) to avoid parsing SVG or decoding PNG at startup. If the SVG
changes, render it in Inkscape at 64 × 64 and export the PNG's straight-alpha RGBA bytes without
a color conversion. The checked-in source remains SVG.
