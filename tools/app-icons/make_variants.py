"""Make the alternative app icons (Settings > Appearance > App icon).

Each variant recolours Quill's own icon: the blue tile takes a new hue and
brightness, while the white feather (low saturation) stays as it is. Two
sizes per variant:

- assets/icons/app/<id>.png        256 px, full bleed (Windows, Linux, tiles)
- assets/icons/app/<id>-macos.png  512 px, macOS grid with its margin (Dock)

The Classic icon is not written here: the app reads it from
assets/icons/hicolor/256x256/apps/quill.png and quill-1024-macos.png.

Run from the repository root:  python tools/app-icons/make_variants.py
"""

import colorsys
import pathlib

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parents[2]
ICONS = ROOT / "assets" / "icons"
OUT = ICONS / "app"

# id -> (hue in degrees, saturation scale, value scale, value floor)
VARIANTS = {
    # Night blue with a faint glow, for dark docks and taskbars.
    "midnight": (222, 0.55, 0.40, 0.06),
    # Warm orange to coral.
    "sunset": (18, 1.0, 1.0, 0.0),
    # Teal green.
    "mint": (160, 0.9, 0.88, 0.0),
    # Purple.
    "violet": (268, 0.85, 0.92, 0.0),
}

# Below this saturation a pixel counts as the feather and keeps its colour;
# from SATURATED up it is fully recoloured, with a blend in between.
GREY = 0.10
SATURATED = 0.22
# Brightness changes only from this saturation up, so the feather's faintly
# blue shading is not darkened into grey patches.
DARKEN_FROM = 0.20
DARKEN_FULL = 0.40

# The source icon's blue sits around this hue; each pixel keeps its offset
# from it, so the tile's gradient survives the recolour.
SOURCE_HUE = 200


def recolour(image, hue, sat_scale, val_scale, val_floor):
    image = image.convert("RGBA")
    pixels = image.load()
    width, height = image.size
    for y in range(height):
        for x in range(width):
            r, g, b, a = pixels[x, y]
            if a == 0:
                continue
            h, s, v = colorsys.rgb_to_hsv(r / 255, g / 255, b / 255)
            weight = min(max((s - GREY) / (SATURATED - GREY), 0.0), 1.0)
            if weight == 0.0:
                continue
            new_h = ((h * 360 - SOURCE_HUE + hue) % 360) / 360
            new_s = min(s * sat_scale, 1.0)
            dark = min(max((s - DARKEN_FROM) / (DARKEN_FULL - DARKEN_FROM), 0.0), 1.0)
            new_v = v + (min(val_floor + v * val_scale, 1.0) - v) * dark
            nr, ng, nb = colorsys.hsv_to_rgb(new_h, new_s, new_v)
            mix = lambda old, new: round((old / 255 * (1 - weight) + new * weight) * 255)
            pixels[x, y] = (mix(r, nr), mix(g, ng), mix(b, nb), a)
    return image


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    full = Image.open(ICONS / "quill-1024-fullbleed.png").resize((256, 256), Image.LANCZOS)
    mac = Image.open(ICONS / "quill-1024-macos.png").resize((512, 512), Image.LANCZOS)
    for name, params in VARIANTS.items():
        recolour(full, *params).save(OUT / f"{name}.png", optimize=True)
        recolour(mac, *params).save(OUT / f"{name}-macos.png", optimize=True)
        print(f"wrote {name}")


if __name__ == "__main__":
    main()
