"""Draws the README's showcase: a rounded icon, a 1280 x 640 banner (also GitHub's social preview size) and light
copies of the store screenshots.

    python3 store/play/tools/showcase.py <captures dir>

<captures dir> holds 1080-wide phone captures with the status bar cut off: follow.png, hifz.png and listen.png (the
same captures compose.py takes). Writes docs/showcase/. The GIFs there were cut from screen recordings with ffmpeg.
"""

import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw

raw = Path(sys.argv[1]).resolve()
here = Path(__file__).resolve().parent
repo = here.parents[2]
out = repo / "docs/showcase"
out.mkdir(parents=True, exist_ok=True)
chrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

# The icon with rounded corners, as launchers show it.
icon = Image.open(repo / "assets/icon/icon.png").convert("RGBA").resize((256, 256), Image.LANCZOS)
mask = Image.new("L", (256 * 4, 256 * 4), 0)
ImageDraw.Draw(mask).rounded_rectangle((0, 0, 256 * 4 - 1, 256 * 4 - 1), radius=58 * 4, fill=255)
icon.putalpha(mask.resize((256, 256), Image.LANCZOS))
icon.save(out / "icon.png")

# The store screenshots, light enough for a README.
for shot in sorted((repo / "store/play/screenshots").glob("screenshot-*.png")):
    n = shot.stem.split("-")[1]
    Image.open(shot).convert("RGB").resize((540, 960), Image.LANCZOS).save(out / f"screen-{n}.jpg", quality=86)

# The banner.
fonts = f"""
@font-face{{font-family:Amiri;font-weight:700;src:url('file://{repo}/assets/fonts/Amiri-Bold.ttf')}}
@font-face{{font-family:Plex;font-weight:400;src:url('file://{here}/fonts/IBMPlexSans-Regular.ttf')}}
@font-face{{font-family:Plex;font-weight:600;src:url('file://{here}/fonts/IBMPlexSans-SemiBold.ttf')}}"""
phones = "".join(
    f'<div class="phone p{i}"><img src="file://{raw}/{name}.png"></div>'
    for i, name in enumerate(["hifz", "follow", "listen"])
)
page = out / "banner.html"
page.write_text(f"""<!doctype html><meta charset=utf-8><style>{fonts}
*{{box-sizing:border-box;margin:0;padding:0}}
body{{width:1280px;height:640px;overflow:hidden;position:relative;color:#F0E9D6;
background:radial-gradient(circle at 78% 30%,#14796D 0,#0B4F4A 38%,#06302D 80%)}}
.t{{position:absolute;left:84px;top:150px;width:560px}}
.icon{{width:112px;height:112px;border-radius:26px;box-shadow:0 0 0 2px rgba(232,196,106,.5),0 20px 40px rgba(0,0,0,.35)}}
.n{{font-family:Amiri;font-weight:700;font-size:104px;line-height:1;margin-top:34px}}
.ar{{color:#E8C46A;font-size:62px;margin-left:16px}}
.s{{font-family:Plex;font-size:29px;line-height:1.4;color:#B9CFC9;margin-top:22px}}
.tags{{font-family:Plex;font-weight:600;font-size:17px;letter-spacing:.6px;color:#E8C46A;margin-top:30px}}
.phone{{position:absolute;width:250px;border-radius:34px;background:#0b0b0c;padding:8px;
box-shadow:0 0 0 2px rgba(232,196,106,.35),0 30px 60px rgba(0,0,0,.45)}}
.phone img{{width:234px;border-radius:27px;display:block}}
.p0{{left:700px;top:150px;transform:rotate(-6deg)}} .p1{{left:870px;top:70px;z-index:2}}
.p2{{left:1040px;top:150px;transform:rotate(6deg)}}</style>
<div class=t><img class=icon src="file://{out}/icon.png">
<div class=n>Waiya<span class=ar>واعية</span></div>
<div class=s>Recite the Quran aloud. Waiya follows each word and marks what you miss.</div>
<div class=tags>HIFZ · OFFLINE · RUST + FLUTTER · OPEN SOURCE</div></div>{phones}""")
subprocess.run(
    [chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
     "--window-size=1280,640", f"--screenshot={out / 'banner.png'}", "--allow-file-access-from-files",
     "--virtual-time-budget=3000", f"file://{page}"],
    check=True, capture_output=True,
)
page.unlink()


def box(x, y, w, h, title, sub, accent=False):
    stroke = "#B8862F" if accent else "#0B4F4A"
    fill = "#FFF8E6" if accent else "#FFFFFF"
    return (f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="14" fill="{fill}" stroke="{stroke}" stroke-width="2"/>'
            f'<text x="{x + w / 2}" y="{y + h / 2 - 4}" class="t">{title}</text>'
            f'<text x="{x + w / 2}" y="{y + h / 2 + 18}" class="s">{sub}</text>')


def arrow(x1, y1, x2, y2):
    return f'<path d="M{x1},{y1} C{(x1 + x2) / 2},{y1} {(x1 + x2) / 2},{y2} {x2},{y2}" class="a" marker-end="url(#h)"/>'


# How it works: the path from the microphone to the page.
svg = f"""<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="380" viewBox="0 0 1200 380">
<defs><marker id="h" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">
<path d="M0,0 L10,5 L0,10 z" fill="#0B4F4A"/></marker></defs>
<style>.t{{font:600 17px Plex;fill:#0B3B37;text-anchor:middle}} .s{{font:400 13px Plex;fill:#5E6B67;text-anchor:middle}}
.a{{fill:none;stroke:#0B4F4A;stroke-width:2}} .h{{font:600 14px Plex;fill:#B8862F;letter-spacing:.5px}}</style>
<rect width="1200" height="380" rx="22" fill="#FBF7EC"/>
<rect x="196" y="34" width="772" height="312" rx="20" fill="#F1E9D2" stroke="#D9C48D" stroke-width="1.5"/>
<text x="220" y="66" class="h">RUST ENGINE · crates/tilawa-engine · on the phone</text>
{box(24, 150, 148, 80, "Microphone", "16 kHz audio")}
{box(222, 150, 168, 80, "Signal", "resample · filterbank")}
{box(412, 150, 168, 80, "Listening model", "Tilawa v3 · ONNX Runtime", accent=True)}
{box(602, 150, 140, 80, "Listener", "what was said")}
{box(786, 84, 158, 80, "Tracker", "where you are")}
{box(786, 216, 158, 80, "Checker", "what you missed")}
{box(1010, 150, 166, 80, "Flutter reader", "the page you see")}
{arrow(172, 190, 220, 190)}{arrow(390, 190, 410, 190)}{arrow(580, 190, 600, 190)}
{arrow(742, 190, 784, 124)}{arrow(742, 190, 784, 256)}{arrow(944, 124, 1008, 190)}{arrow(944, 256, 1008, 190)}
</svg>"""
page.write_text(f"""<!doctype html><meta charset=utf-8><style>{fonts}*{{margin:0}}body{{width:1200px;height:380px;overflow:hidden}}
</style>{svg}""")
subprocess.run(
    [chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=2",
     "--window-size=1200,380", f"--screenshot={out / 'how-it-works.png'}", "--allow-file-access-from-files",
     "--virtual-time-budget=3000", f"file://{page}"],
    check=True, capture_output=True,
)
page.unlink()
print(f"wrote icon.png, banner.png, how-it-works.png and screen-*.jpg to {out}")
