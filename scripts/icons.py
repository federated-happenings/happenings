#!/usr/bin/env python3
"""Draws all app icons, start images and the general share picture from one source.

Run it after changing the mark:  pip install playwright pillow && python3 scripts/icons.py
The results are checked in, so nobody needs this to build Happenings.
"""
import io
import math
import pathlib
import re

from PIL import Image
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parent.parent
STATIC = ROOT / "crates/server/static"
OUT = STATIC / "icons"
COLUMN = re.search(r'<path d="([^"]+)"', (STATIC / "icon.svg").read_text()).group(1)
WALL, BLACK = "#d3d7d5", "#000000"
YELLOW, BLUE, GREEN, PINK = "#ffd43b", "#9db8f2", "#3fb87a", "#ff9fc6"

# Posters for the icon: fewer and larger than in the running mark, so they hold at 32 px.
# (start angle, width, top, height, colour); the visible side goes from -90 to 90 degrees.
POSTERS = [
    (-90, 64, 1376, 250, BLUE),
    (-90, 64, 1640, 176, PINK),
    (-20, 70, 1376, 180, PINK),
    (-20, 70, 1570, 246, YELLOW),
    (56, 34, 1376, 300, GREEN),
    (56, 34, 1690, 126, BLUE),
]


def patch(a, w, y, h, fill):
    x = lambda t: 1544 + 123 * math.sin(math.radians(t))
    v = lambda t, b: b + 21 * math.cos(math.radians(t))
    l, r = max(-90, a), min(90, a + w)
    return (
        f'<path fill="{fill}" d="M{x(l):.1f} {v(l, y):.1f}A123 21 0 0 0 {x(r):.1f} {v(r, y):.1f}'
        f'L{x(r):.1f} {v(r, y + h):.1f}A123 21 0 0 1 {x(l):.1f} {v(l, y + h):.1f}Z"/>'
    )


def ring(y, colour):
    return (
        f'<path d="M1679,{1326 + y}C1679,{1326 + y} 1666.8,{1347 + y} 1544,{1347 + y}C1421.2,{1347 + y} 1411,{1326 + y} 1411,{1326 + y}" '
        f'fill="none" stroke="{colour}" stroke-width="33.3" stroke-linecap="square"/>'
    )


def column(ink=BLACK, gap=WALL, posters=POSTERS):
    body = f'<path d="{COLUMN}" fill="{ink}"/>' + "".join(patch(*p) for p in posters)
    return body + ring(0, gap) + ring(519, gap)


def icon(back, height, centre=0.5, radius=0, inset=0, posters=POSTERS, ink=BLACK):
    """A square of 1024 with the column `height` high (share of the square)."""
    s = height * 1024 / 791
    x, y = 512 - 1544 * s, centre * 1024 - 1595.5 * s
    side = 1024 - 2 * inset
    plate = f'<rect x="{inset}" y="{inset}" width="{side}" height="{side}" rx="{radius}" fill="{back}"/>' if back else ""
    clip = f'<clipPath id="c"><rect x="{inset}" y="{inset}" width="{side}" height="{side}" rx="{radius}"/></clipPath>'
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">{clip}{plate}'
        f'<g clip-path="url(#c)"><g transform="translate({x:.2f} {y:.2f}) scale({s:.4f})">{column(ink, back or WALL, posters)}</g></g></svg>'
    )


def mono():
    """Only shape: Android tints it, so posters are holes."""
    holes = "".join(patch(a, w, y, h, "#000") for a, w, y, h, _ in POSTERS)
    s = 0.62 * 1024 / 791
    x, y = 512 - 1544 * s, 512 - 1595.5 * s
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><mask id="m" maskUnits="userSpaceOnUse" x="1300" y="1100" width="500" height="1000">'
        f'<rect x="1300" y="1100" width="500" height="1000" fill="#fff"/>{holes}{ring(0, "#000")}{ring(519, "#000")}</mask>'
        f'<g transform="translate({x:.2f} {y:.2f}) scale({s:.4f})"><path mask="url(#m)" d="{COLUMN}" fill="#fff"/></g></svg>'
    )


def glyph(path):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><rect width="96" height="96" rx="20" fill="{BLACK}"/>'
        f'<path transform="translate(24 24) scale(2)" fill="{YELLOW}" fill-rule="evenodd" d="{path}"/></svg>'
    )


# Cropped, the column fills the square; whole, it would be a thin stroke in the middle.
CROP = dict(height=1.5, centre=0.88)
FULL = icon(YELLOW, **CROP)  # iOS and macOS cut their own corners
SAFE = icon(YELLOW, height=1.3, centre=0.85)  # Android and Chrome on the Mac cut into a circle or a squircle
PLATE = icon(YELLOW, **CROP, radius=176, inset=24)  # Windows and Linux show it as it is
TINY = icon(YELLOW, height=1.75, centre=0.97, radius=176)
SHORTCUTS = {
    "weekend": "M3 4h18v17H3ZM6 10v8h12v-8Z",
    "discover": "M4 3h12v15H4ZM18 6h3v15H8v-1.500h10Z",
    "going": "M3 12l3-3 4 4 8-9 3 3-11 12Z",
    "search": "M10 3a7 7 0 1 0 4.200 12.600L19 20.500l2-2-4.900-4.900A7 7 0 0 0 10 3Zm0 3a4 4 0 1 1 0 8 4 4 0 0 1 0-8Z",
}
# Portrait start images for iPhone and iPad: width, height, pixel ratio.
STARTS = [
    (440, 956, 3), (402, 874, 3), (420, 912, 3), (430, 932, 3), (393, 852, 3), (428, 926, 3), (390, 844, 3), (375, 812, 3),
    (414, 896, 3), (414, 896, 2), (375, 667, 2), (1032, 1376, 2), (1024, 1366, 2), (834, 1210, 2), (834, 1194, 2), (820, 1180, 2), (768, 1024, 2), (744, 1133, 2),
]


def main():
    OUT.mkdir(exist_ok=True)
    with sync_playwright() as p:
        browser = p.chromium.launch()

        def draw(svg, w, h=None):
            page = browser.new_page(viewport={"width": w, "height": h or w})
            page.set_content(f"<style>*{{margin:0}}svg{{display:block;width:{w}px;height:{h or w}px}}</style>{svg}")
            png = page.screenshot(omit_background=True)
            page.close()
            return Image.open(io.BytesIO(png))

        def save(image, name, flat=False):
            if flat:
                image = image.convert("RGB")
            image.save(OUT / name, optimize=True)

        for n in (48, 96, 128, 192, 256, 384, 512, 1024):
            save(draw(TINY if n < 64 else PLATE, n), f"any-{n}.png")
        for n in (192, 512, 1024):
            save(draw(SAFE, n), f"maskable-{n}.png", flat=True)
        save(draw(mono(), 512), "mono-512.png")
        save(draw(FULL, 180), "apple-180.png", flat=True)
        for name, path in SHORTCUTS.items():
            save(draw(glyph(path), 96), f"go-{name}.png")
        big = draw(TINY, 256)
        big.save(STATIC / "favicon.ico", sizes=[(16, 16), (32, 32), (48, 48)])
        (STATIC / "favicon.svg").write_text(TINY)
        for w, h, r in STARTS:
            s = 300 / 791
            mark = f'<g transform="translate({w / 2 - 1544 * s:.1f} {h / 2 - 1595.5 * s:.1f}) scale({s:.4f})">{column()}</g>'
            svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{WALL}"/>{mark}</svg>'
            image = draw(svg, w * r, h * r).convert("P", palette=Image.ADAPTIVE, colors=48)
            save(image, f"start-{w * r}x{h * r}.png")
        browser.close()
    tags = "\n".join(
        f'<link rel="apple-touch-startup-image" media="(device-width: {w}px) and (device-height: {h}px) and (-webkit-device-pixel-ratio: {r}) and (orientation: portrait)" href="/static/icons/start-{w * r}x{h * r}.png">'
        for w, h, r in STARTS
    )
    (ROOT / "crates/server/templates/components/start_images.html").write_text(tags + "\n")


if __name__ == "__main__":
    main()
