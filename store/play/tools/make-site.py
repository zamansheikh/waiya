"""Writes docs/index.html and docs/privacy/index.html (the privacy policy page) from store/play/privacy-policy.md.

    python3 store/play/tools/make-site.py

Edit the policy in privacy-policy.md, then run this; never edit the HTML by hand.
"""

import html
import re
from pathlib import Path

repo = Path(__file__).resolve().parents[3]
source = (repo / "store/play/privacy-policy.md").read_text()
effective = re.search(r"Effective ([^.]+)\.", source).group(1)
body = source.split("\n", 3)[3]  # without the title and the note on where it is published


def inline(t: str) -> str:
    t = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", html.escape(t, quote=False))
    t = re.sub(r"(https://[^\s<]+[^\s<.,])", r'<a href="\1">\1</a>', t)
    return re.sub(r"\b([\w.+-]+@[\w-]+\.[\w.]+[a-z])\b", r'<a href="mailto:\1">\1</a>', t)


out: list[str] = []
para: list[str] = []
items: list[str] = []


def flush() -> None:
    if para:
        out.append("<p>" + inline(" ".join(para)) + "</p>")
        para.clear()
    if items:
        out.append("<ul>" + "".join(f"<li>{inline(i)}</li>" for i in items) + "</ul>")
        items.clear()


for line in body.splitlines():
    if line.startswith("## "):
        flush()
        out.append(f"<h2>{inline(line[3:])}</h2>")
    elif line.startswith("- "):
        if para:
            flush()
        items.append(line[2:])
    elif not line.strip():
        flush()
    else:
        para.append(line)
flush()

STYLE = """<style>
:root{color-scheme:light dark;--bg:#FBF7EC;--ink:#1B2523;--muted:#5E6B67;--accent:#0B4F4A;--gold:#B8862F;--line:#E6DCC0}
@media (prefers-color-scheme:dark){:root{--bg:#0C2220;--ink:#F0E9D6;--muted:#A9C2BC;--accent:#6FD0C2;--gold:#E8C46A;--line:#24413D}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:17px/1.6 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:720px;margin:0 auto;padding:48px 24px 80px}header{display:flex;align-items:center;gap:16px;margin-bottom:32px}
header img{width:64px;height:64px;border-radius:16px}header a{color:inherit;text-decoration:none}
.name{font:700 28px/1.1 Georgia,serif}.ar{color:var(--gold);margin-left:8px}
h1{font:700 34px/1.2 Georgia,serif;margin:0 0 4px}h2{font:700 22px/1.3 Georgia,serif;margin:36px 0 8px;color:var(--accent)}
.muted{color:var(--muted)}
.cta{display:inline-block;margin:8px 0 4px;padding:14px 26px;border-radius:12px;background:var(--accent);color:var(--bg);font-weight:600;text-decoration:none}a{color:var(--accent)}li{margin:4px 0}footer{margin-top:48px;padding-top:16px;border-top:1px solid var(--line);font-size:15px}
</style>"""
HEAD = ('<header><a href="{root}"><img src="{root}icon.png" alt=""></a><a href="{root}"><span class=name>Waiya'
        '<span class=ar lang=ar>واعية</span></span></a></header>')
TOP = '<!doctype html>\n<html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">\n'

(repo / "docs/privacy").mkdir(parents=True, exist_ok=True)
(repo / "docs/privacy/index.html").write_text(f"""{TOP}<title>Waiya privacy policy</title>{STYLE}</head>
<body><main>{HEAD.format(root='../')}
<h1>Privacy policy</h1><p class=muted>Effective {effective}</p>
{chr(10).join(out)}
<footer class=muted><a href="../">Waiya</a></footer>
</main></body></html>
""")
(repo / "docs/index.html").write_text(f"""{TOP}<title>Waiya: recite and memorize the Quran</title>{STYLE}</head>
<body><main>{HEAD.format(root='./')}
<h1>Recite the Quran aloud. Waiya follows you.</h1>
<p><a class=cta href="https://play.google.com/store/apps/details?id=com.silifton.waiya">Get it on Google Play</a></p>
<p>Waiya listens as you recite and follows you word by word on a page in the Uthmani script. When you skip an ayah,
leave out a word, add one or say a different one, it marks the place, so you know what to revise. Hifz mode hides the
page until you recite it.</p>
<p>It listens on your phone and works offline after a one-time download. Your voice is never recorded or sent
anywhere.</p>
<p>Waiya is a revision helper, not a replacement for a teacher: it can miss a mistake or mark one you did not make.</p>
<h2>Support</h2>
<p>Questions or problems: write to <a href="mailto:hello@silifton.com">hello@silifton.com</a>, or open an issue at
<a href="https://github.com/zamansheikh/waiya/issues">github.com/zamansheikh/waiya</a>.</p>
<footer class=muted><a href="privacy/">Privacy policy</a> · <a href="https://github.com/zamansheikh/waiya">Source code</a>
(MIT) · Waiya follows your recitation with a port of the open-source Tilawa engine. Quran text from the Tanzil
Project.</footer>
</main></body></html>
""")
print("wrote docs/index.html and docs/privacy/index.html")
