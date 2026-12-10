#!/usr/bin/env python3
"""Draws Waiya's app icon: the letter ع (ʿayn, the heart of و-ع-ي, "to take in and keep") in gold on deep teal, with
sound arcs reaching it. Its head curves like an ear; the name is from 69:12, "an ear that retains" (أذن واعية).

    python3 tools/make-icon.py [variant]     writes assets/icon/*.png (then: dart run flutter_launcher_icons)

Drawn at 4x and scaled down, so edges are smooth. The glyph is Amiri Bold (SIL OFL, assets/icon/fonts/).
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "icon"
FONT = OUT / "fonts" / "Amiri-Bold.ttf"
N = 1024
S = 4  # supersampling
TEAL_TOP, TEAL_BOTTOM = (16, 110, 100), (6, 52, 48)
GOLD_TOP, GOLD_BOTTOM = (248, 224, 150), (205, 156, 70)


def gradient(size, top, bottom, diagonal=False):
    w, h = size
    img = Image.new("RGB", size)
    px = img.load()
    for y in range(h):
        for x in range(w):
            t = ((x + y) / (w + h)) if diagonal else (y / h)
            px[x, y] = tuple(round(a + (b - a) * t) for a, b in zip(top, bottom))
    return img


def glyph_mask(height_frac, center=(0.5, 0.5)):
    """The letter as an alpha mask on the canvas, its ink box `height_frac` of the canvas tall, centred on `center`."""
    big = N * S
    font = ImageFont.truetype(str(FONT), int(big * height_frac * 1.6))
    probe = Image.new("L", (big * 2, big * 2))
    ImageDraw.Draw(probe).text((big, big), "ع", font=font, fill=255, anchor="mm")
    box = probe.getbbox()
    ink = probe.crop(box)
    scale = big * height_frac / ink.height
    ink = ink.resize((round(ink.width * scale), round(ink.height * scale)), Image.LANCZOS)
    mask = Image.new("L", (big, big))
    mask.paste(ink, (round(big * center[0] - ink.width / 2), round(big * center[1] - ink.height / 2)))
    return mask


def head_arcs(mask, height_frac):
    """Two sound arcs just left of the letter's head, curving toward it like waves arriving at an ear."""
    big = N * S
    left, top, right, bottom = mask.getbbox()
    h = bottom - top
    band = mask.crop((0, top, big, top + round(h * 0.3)))  # the head is the top third of the letter
    head_left = band.getbbox()[0]
    head_cy = top + h * 0.14
    gap, step, width = h * 0.08, h * 0.095, round(h * 0.042)
    radius = h * 0.24
    cx = head_left - gap - radius  # the source, far left: every arc is part of a circle around it
    arcs = Image.new("L", (big, big))
    d = ImageDraw.Draw(arcs)
    for i, alpha in enumerate((255, 165)):
        r = radius - i * step
        d.arc((cx - r, head_cy - r, cx + r, head_cy + r), -38, 38, fill=alpha, width=width)
    return arcs


def gold(mask):
    big = N * S
    layer = gradient((64, 64), GOLD_TOP, GOLD_BOTTOM).resize((big, big), Image.BICUBIC).convert("RGBA")
    layer.putalpha(mask)
    return layer


def background():
    big = N * S
    bg = gradient((64, 64), TEAL_TOP, TEAL_BOTTOM, diagonal=True).resize((big, big), Image.BICUBIC).convert("RGBA")
    glow = Image.new("L", (big, big))
    ImageDraw.Draw(glow).ellipse((big * 0.2, big * 0.18, big * 0.8, big * 0.78), fill=70)
    glow = glow.filter(ImageFilter.GaussianBlur(big * 0.12))
    light = Image.new("RGBA", (big, big), (40, 160, 145, 255))
    light.putalpha(glow)
    return Image.alpha_composite(bg, light)


def symbol(height_frac, with_arcs):
    """The letter, and with `with_arcs` the sound arcs, as one alpha mask."""
    # The head opens to the left; with arcs the letter moves right a little to keep the whole centred.
    mask = glyph_mask(height_frac, (0.5 + (0.045 if with_arcs else 0.0), 0.5))
    if with_arcs:
        mask = ImageChops.lighter(mask, head_arcs(mask, height_frac))
    return mask


def save(img, name):
    img.resize((N, N), Image.LANCZOS).save(OUT / name)
    print(OUT / name)


def main(variant):
    with_arcs = variant != "plain"
    full = Image.alpha_composite(background(), gold(symbol(0.58, with_arcs)))
    save(full.convert("RGB"), "icon.png")  # iOS and older Android: no transparency
    # Android adaptive icon: the system crops to a shape and may zoom; everything must sit in the central 66%.
    save(gold(symbol(0.42, with_arcs)), "foreground.png")
    save(background().convert("RGB"), "background.png")
    mono = Image.new("RGBA", (N * S, N * S), (255, 255, 255, 0))
    mono.putalpha(symbol(0.42, with_arcs))
    save(mono, "monochrome.png")  # Android 13 themed icons


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "arcs")
