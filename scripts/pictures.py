#!/usr/bin/env python3
"""Takes the pictures of the app: README header, share picture, and the screenshots that
phones show before installing. Needs a running instance with sample data only:

    HAPPENINGS_DEMO=true HAPPENINGS_DATA_DIR=$(mktemp -d) cargo run -p happenings-server
    python3 scripts/pictures.py http://localhost:4277
"""
import pathlib
import sys

from PIL import Image
from playwright.sync_api import sync_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:4277"
ROOT = pathlib.Path(__file__).resolve().parent.parent
ICONS, DOCS = ROOT / "crates/server/static/icons", ROOT / "docs/images"
VENUES = ["hof-12", "kellerclub", "kino-im-hof", "laden-an-der-ecke", "galerie-talachse"]
SCENE = """([posters, w, h, left, mark, font, size]) => {
  const column = document.querySelector('#mark svg').outerHTML;
  document.body.innerHTML = `<div class="hd"><div class="l">${column}<div class="hp-n">happenings</div></div><div class="r">${posters.join('')}</div></div>`;
  const s = document.createElement('style');
  s.textContent = `body{overflow:hidden}.hd{height:${h}px;display:grid;grid-template-columns:${left}px 1fr;align-items:center;background:#d3d7d5;color:#000}
    .l{padding-left:56px}.l svg{height:${mark}px;width:auto;display:block!important;margin-bottom:18px}.l .hp-n{font-size:${font}px}
    .r{display:flex;gap:12px;align-items:flex-start;height:${h}px}.r .hp-ticket{width:${size}px!important;flex:none}.r .hp-ticket:nth-child(even){margin-top:${h - size * 1.414 - 24}px}`;
  document.head.append(s);
}"""


def quiet(path, colours=128):
    """Flat colours need no 24 bits."""
    Image.open(path).convert("RGB").convert("P", palette=Image.ADAPTIVE, colors=colours).save(path, optimize=True)


with sync_playwright() as p:
    browser = p.chromium.launch(args=["--no-proxy-server"])

    def context(w, h, scale, state=None):
        return browser.new_context(viewport={"width": w, "height": h}, device_scale_factor=scale, storage_state=state, service_workers="block")

    phone = context(390, 780, 2)
    page = phone.new_page()
    page.goto(BASE + "/start")
    page.fill("input[name=place]", "Wuppertal")
    page.click("main button[data-main]")
    page.goto(BASE + "/start?schritt=3")
    page.click("main button[data-main]")
    for venue in VENUES[:2]:
        page.goto(f"{BASE}/ort/{venue}")
        page.locator("button", has_text="Folgen").first.click()
        page.wait_for_timeout(200)
    for path, name in (("/", "screen-wall"), ("/ort/kellerclub", "screen-venue")):
        page.goto(BASE + path)
        page.wait_for_timeout(600)
        page.screenshot(path=ICONS / f"{name}.png")
        quiet(ICONS / f"{name}.png")
    wide = context(1440, 900, 1).new_page()
    wide.goto(BASE + "/")
    wide.wait_for_timeout(700)
    wide.screenshot(path=ICONS / "screen-wide.png")
    quiet(ICONS / "screen-wide.png")

    posters = []
    for venue in VENUES:
        page.goto(f"{BASE}/ort/{venue}")
        posters.append(page.locator("#look .hp-ticket").first.evaluate("e => e.outerHTML"))
    for file, w, h, scale, left, mark, font, size in (
        (DOCS / "header.png", 1280, 440, 2, 420, 190, 84, 232),
        (ICONS / "share.png", 1200, 630, 1, 440, 300, 92, 340),
    ):
        scene = context(w, h, scale).new_page()
        scene.goto(BASE + "/offline")
        scene.evaluate(SCENE, [posters, w, h, left, mark, font, size])
        scene.wait_for_timeout(700)
        scene.screenshot(path=file)
        quiet(file, 200)
    browser.close()
