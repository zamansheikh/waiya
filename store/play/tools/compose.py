"""Draws the Play Store screenshots, feature graphic and icon from phone captures.

    python3 store/play/tools/compose.py <captures dir> <out dir>

<captures dir> holds 1080-wide phone screenshots with the status bar cut off, named as in SHOTS. Pages are written as
HTML and rendered with headless Chrome. Fonts: Amiri (assets/fonts) and IBM Plex Sans (tools/fonts), both OFL.
"""

import subprocess
import sys
from pathlib import Path

from PIL import Image

raw, out = (Path(a).resolve() for a in sys.argv[1:3])
here = Path(__file__).resolve().parent
repo = here.parents[2]
chrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
work = out / "html"
work.mkdir(parents=True, exist_ok=True)
(out / "screenshots").mkdir(exist_ok=True)

FONTS = f"""
@font-face{{font-family:Amiri;font-weight:700;src:url('file://{repo}/assets/fonts/Amiri-Bold.ttf')}}
@font-face{{font-family:Amiri;font-weight:400;src:url('file://{repo}/assets/fonts/Amiri-Regular.ttf')}}
@font-face{{font-family:Plex;font-weight:400;src:url('file://{here}/fonts/IBMPlexSans-Regular.ttf')}}
@font-face{{font-family:Plex;font-weight:600;src:url('file://{here}/fonts/IBMPlexSans-SemiBold.ttf')}}
*{{box-sizing:border-box;margin:0;padding:0}} body{{overflow:hidden}}"""

TEAL = ("#06302D", "#0B4F4A", "#F0E9D6", "#A9C2BC", "#E8C46A")  # background top, bottom, headline, text, accent
PAPER = ("#FBF7EC", "#F1E9D2", "#0B3B37", "#5E6B67", "#B8862F")

SHOTS = [
    ("home", PAPER, "Recite. Waiya finds your place.",
     "Start anywhere in the Quran. Waiya listens and opens the page you are on."),
    ("follow", TEAL, "Follows you word by word",
     "The word you are reciting glows, and the page moves with you."),
    ("skip", PAPER, "Marks what you leave out",
     "Skipped a word or jumped ahead? Waiya marks the place on the page."),
    ("hifz", TEAL, "Hifz mode hides the page",
     "Words appear only as you recite them, so you test your memory, not your eyes."),
    ("summary", PAPER, "A summary when you stop",
     "Accuracy, time and each mistake, one tap away from its place on the page."),
    ("listen", TEAL, "Listen before you recite",
     "Tap an ayah to hear it, or repeat it until you know it. 14 reciters to choose from."),
    ("dark", PAPER, "Easy on the eyes at night",
     "A calm dark page in the Uthmani script, for late revision."),
    ("private", TEAL, "Your voice stays on your phone",
     "Waiya listens on the device and works offline. Nothing you recite is recorded or sent."),
]


def render(html: str, name: str, size: tuple[int, int], target: Path) -> None:
    page = work / f"{name}.html"
    page.write_text(html)
    subprocess.run(
        [chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1",
         f"--window-size={size[0]},{size[1]}", f"--screenshot={target}", "--allow-file-access-from-files",
         "--virtual-time-budget=3000", f"file://{page}"],
        check=True, capture_output=True,
    )


for i, (name, (top, bottom, head, text, accent), title, sub) in enumerate(SHOTS, 1):
    ring = "rgba(232,196,106,.35)" if top == TEAL[0] else "rgba(11,59,55,.18)"
    html = f"""<!doctype html><meta charset=utf-8><style>{FONTS}
body{{width:1242px;height:2208px;background:linear-gradient(160deg,{top},{bottom});position:relative}}
.top{{padding:132px 96px 0}}
.bar{{width:110px;height:12px;border-radius:6px;background:{accent};margin-bottom:40px}}
h1{{font-family:Amiri;font-weight:700;font-size:100px;line-height:1.1;color:{head}}}
p{{font-family:Plex;font-size:42px;line-height:1.38;color:{text};margin-top:30px;max-width:1010px}}
.phone{{position:absolute;left:241px;bottom:48px;width:760px;border-radius:72px;background:#0b0b0c;padding:16px;
box-shadow:0 0 0 3px {ring},0 50px 100px rgba(0,0,0,.32)}}
.phone img{{width:728px;border-radius:58px;display:block}}</style>
<div class=top><div class=bar></div><h1>{title}</h1><p>{sub}</p></div>
<div class=phone><img src="file://{raw}/{name}.png"></div>"""
    render(html, f"shot_{i:02d}", (1242, 2208), out / "screenshots" / f"screenshot-{i:02d}.png")

icon = repo / "assets/icon/icon.png"
render(f"""<!doctype html><meta charset=utf-8><style>{FONTS}
body{{width:1024px;height:500px;background:linear-gradient(150deg,#06302D,#0B4F4A 70%,#106E64);position:relative;color:#F0E9D6}}
.icon{{position:absolute;left:84px;top:110px;width:280px;height:280px;border-radius:64px;
box-shadow:0 0 0 2px rgba(232,196,106,.45),0 30px 60px rgba(0,0,0,.35)}}
.t{{position:absolute;left:430px;top:96px;right:60px}}
.n{{font-family:Amiri;font-weight:700;font-size:112px;line-height:1}}
.ar{{font-family:Amiri;font-weight:700;font-size:64px;color:#E8C46A;margin-left:18px}}
.s{{font-family:Plex;font-size:31px;line-height:1.4;color:#A9C2BC;margin-top:26px;max-width:520px}}</style>
<img class=icon src="file://{icon}"><div class=t><div class=n>Waiya<span class=ar>واعية</span></div>
<div class=s>Recite the Quran aloud. Waiya follows you word by word and catches what you miss.</div></div>""",
       "feature", (1024, 500), out / "feature-graphic.png")

Image.open(icon).convert("RGB").resize((512, 512), Image.LANCZOS).save(out / "icon-512.png")
print(f"wrote {len(SHOTS)} screenshots, feature-graphic.png and icon-512.png to {out}")
