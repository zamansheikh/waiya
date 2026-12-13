#!/usr/bin/env python3
"""Writes the pronunciation shown under each word, in Latin and in Bangla letters.

    python3 tools/make-pronunciation.py [path/to/ref-v3.json]

Source: the phonemes in upstream's reference (@tilawa/core assets/ref-v3.json, MIT, phonemized from the Tanzil Uthmani
text with quran-transcript), the same ones the engine listens for. They are the sounds of a connected recitation of
the ayah with a stop at its end, so idgham, iqlab, dropped alifs and stopped endings are already in them; this script
only spells them. Nothing is translated and nothing is guessed from the Arabic letters. tools/check-pronunciation.py
checks those sounds against the marks of the text. What is recited but written in neither is in IMALA and SAKT below.

Output: assets/quran/pronunciation-{english,bangla}.json, {"v":1,"s":[surah][ayah] -> words joined by one space}, word
for word the same as quran.json. A space inside a word (the opening letters, "Alif Laam Meem") is a no-break space.

Each word carries the sounds printed copies give it: a consonant that has no vowel of its own at the start of a word
(the l of al-, or the first half of a doubled letter) is spelled at the end of the word before, as in "Bismil laahir
rahmaanir raheem".

Every ayah is checked: the spelling is decoded again and must give back the phonemes it came from (in Bangla, up to
the letters that share one: see BANGLA_CLASS).
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_REF = str(ROOT / "parity/node_modules/@tilawa/core/assets/ref-v3.json")
NBSP = " "
SHORT, LONG = "aiu", "AIUE"  # E: the one imala, see IMALA
VOWELS = set(SHORT + LONG)

# The letters that open 29 surahs, by their Uthmani spelling: each is read by its name.
LETTERS = {
    "ا": ("Alif", "আলিফ"), "ل": ("Laam", "লা-ম"), "م": ("Meem", "মী-ম"), "ص": ("Ṣaad", "সা-দ"), "ر": ("Raa", "রা-"),
    "ك": ("Kaaf", "কা-ফ"), "ه": ("Haa", "হা-"), "ي": ("Yaa", "ইয়া-"), "ع": ("‘Ayn", "‘আইন"), "ط": ("Ṭaa", "ত্বা-"),
    "س": ("Seen", "সী-ন"), "ح": ("Ḥaa", "হা-"), "ق": ("Qaaf", "ক্বা-ফ"), "ن": ("Noon", "নূ-ন"),
}
HARAKAT = set("ًٌٍَُِّْ")

ENGLISH = {
    "ء": "’", "ب": "b", "ت": "t", "ث": "th", "ج": "j", "ح": "ḥ", "خ": "kh", "د": "d", "ذ": "dh", "ر": "r", "ز": "z",
    "س": "s", "ش": "sh", "ص": "ṣ", "ض": "ḍ", "ط": "ṭ", "ظ": "ẓ", "ع": "‘", "غ": "gh", "ف": "f", "ق": "q", "ك": "k",
    "ل": "l", "م": "m", "ن": "n", "ه": "h", "و": "w", "ي": "y", "ں": "n",
    "a": "a", "i": "i", "u": "u", "A": "aa", "I": "ee", "U": "oo", "E": "ē",
}

BANGLA = {
    "ب": "ব", "ت": "ত", "ث": "ছ", "ج": "জ", "ح": "হ", "خ": "খ", "د": "দ", "ذ": "য", "ر": "র", "ز": "য", "س": "স",
    "ش": "শ", "ص": "স", "ض": "দ্ব", "ط": "ত্ব", "ظ": "য", "غ": "গ", "ف": "ফ", "ق": "ক্ব", "ك": "ক", "ل": "ল",
    "م": "ম", "ن": "ন", "ه": "হ", "ں": "ন",
}
# Letters Bangla writes alike, so the check compares them alike. The Arabic above tells them apart.
BANGLA_CLASS = {"ه": "ح", "ص": "س", "ز": "ذ", "ظ": "ذ", "ں": "ن"}
# Doubled letters Bangla readers know as one shape (রাব্বি); the others are written twice (শাররি, নাফফা-ছা-তি).
JOINED = set("কজতদনবমল")
SIGN = {"a": "া", "i": "ি", "u": "ু", "A": "া-", "I": "ী", "U": "ূ", "E": "ে-"}
FREE = {"a": "আ", "i": "ই", "u": "উ", "A": "আ-", "I": "ঈ", "U": "ঊ"}
WAW = {"a": "ও\u09dfা", "i": "ও\u09dfি", "u": "উ", "A": "ও\u09dfা-", "I": "ও\u09dfী", "U": "ঊ"}
YAA_FIRST = {"a": "ই\u09dfা", "i": "ই\u09dfি", "u": "ইউ", "A": "ই\u09dfা-", "I": "ই\u09dfী", "U": "ইঊ"}

# What recitation adds and neither the phonemes nor the letters show. (surah, ayah, word) from 1.
IMALA = {(11, 41, 6)}  # majrēhaa: the long a leans to e, the only one in Hafs
SAKT = {(18, 1, 11), (36, 52, 6), (75, 27, 2), (83, 14, 2)}  # a short pause without a breath, then read on
PAUSE = "…"


def units_of(phonemes, gem):
    """[(consonant, doubled, vowel or None)]: every vowel follows a consonant (asserted)."""
    out, i = [], 0
    while i < len(phonemes):
        c = phonemes[i]
        assert c not in VOWELS, phonemes
        v = phonemes[i + 1] if i + 1 < len(phonemes) and phonemes[i + 1] in VOWELS else None
        out.append((c, gem[i] == "1", v))
        i += 2 if v else 1
    return out


def words_of(ayah):
    """The ayah's words as units, with vowelless first consonants moved to the word before."""
    words, at = [], 0
    for p in ayah["p"].split("|"):
        units = units_of(p, ayah["aux"]["gem"][at : at + len(p)])
        at += len(p) + 1
        c, doubled, v = units[0]
        if words and (doubled or v is None):
            assert words[-1][-1][2] in SHORT, ayah["p"]  # it always lands after a short vowel
            words[-1].append((c, False, None))
            units = [(c, False, v)] + units[1:] if doubled else units[1:]
        assert units[0][2] is not None and not units[0][1], (ayah["s"], ayah["a"], p)
        words.append(units)
    assert len(words) == len(ayah["w"])
    for s, a, w in IMALA:
        if (s, a) == (ayah["s"], ayah["a"]):
            assert "\u06ea" in ayah["w"][w - 1]  # the text marks it
            at = next(i for i, u in enumerate(words[w - 1]) if u[2] == "A")
            words[w - 1][at] = words[w - 1][at][:2] + ("E",)
    return words


def english(units):
    out = ""
    for i, (c, doubled, v) in enumerate(units):
        s = ENGLISH[c]
        if c == "ء" and i == 0:
            s = ""
        if c == "ه" and out[-1:] in ("t", "d", "s", "k", "g"):
            s = "-h"  # yud-hinoon: not the dh of dhaalika
        out += s * (2 if doubled else 1) + (ENGLISH[v] if v else "")
    return out


def bangla(units):
    out, before = "", None  # the vowel just written, if any
    for i, (c, doubled, v) in enumerate(units):
        following = units[i + 1] if i + 1 < len(units) else None
        if c == "ء":
            # wa-iyyaakum is not wayyaakum: the hamza is written where the next letters would hide it.
            if v == "i" and before == "a" and following and following[0] == "ي" and following[1]:
                out += "’"
            out += FREE[v] if v else "’"
        elif c == "ع":
            out += "‘" * (2 if doubled else 1) + (FREE[v] if v else "")
        elif c == "و":
            out += ("ও" if doubled and v else "") + (WAW[v] if v else "ও")
        elif c == "ي":
            if v is None:
                out += "ই"
            elif doubled:
                out += ("ই" if before == "a" else "") + "\u09df্য" + SIGN[v]
            elif out == "ই":
                out += YAA_FIRST[v]  # iyaabahum (88:25), not yaabahum
            else:
                # After a vowelless ayn the short form too: sa‘-yan, where an ই would read sa-‘iyan.
                out += "\u09df" + SIGN[v] if before or out.endswith("‘") else YAA_FIRST[v]
        else:
            s = BANGLA[c]
            if doubled and v:
                s = s + ("্" if s in JOINED else "") + s
            out += s + (SIGN[v] if v else "")
        before = v
    return out


def decode_english(text):
    """The spelling of a whole ayah back to consonants and vowels, doubled letters as two."""
    names = sorted(((s, c) for c, s in ENGLISH.items() if c != "ں"), key=lambda x: -len(x[0]))
    out = []
    for word in text.split(" "):
        if word[0] in "aiueo":
            out.append("ء")
        word = word.replace("-", "\0")
        i = 0
        while i < len(word):
            if word[i] == "\0":
                i += 1
                continue
            s, c = next((s, c) for s, c in names if word.startswith(s, i))
            out.append(c)
            i += len(s)
    return "".join(out)


def decode_bangla(text):
    free = {"আ-": "A", "আ": "a", "ই": "i", "উ": "u", "ঈ": "I", "ঊ": "U"}
    sign = {"া-": "A", "া": "a", "ি": "i", "ী": "I", "ু": "u", "ূ": "U", "ে-": "E"}
    cons = sorted({s: BANGLA_CLASS.get(c, c) for c, s in BANGLA.items()}.items(), key=lambda x: -len(x[0]))
    out = []
    for word in text.split(" "):
        i, last = 0, ""  # last: "v" after a vowel, "c" after a consonant
        while i < len(word):
            rest = word[i:]
            if rest.startswith("ই\u09df্য") and last == "v":  # ayy: this ই is the first half of the doubled yaa
                i += 1
            elif rest.startswith("\u09df্য"):
                out += ["ي", "ي"]
                i, last = i + 3, "c"
            elif i == 0 and rest.startswith("ইই\u09df"):
                out += ["ء", "i", "ي"]
                i, last = 3, "c"
            elif rest.startswith("ও\u09df"):
                out.append("و")
                i, last = i + 2, "c"
            elif rest[0] == "ও":
                out.append("و")
                i, last = i + 1, "half"
            elif rest.startswith("ই\u09df") and last not in ("v", "ayn") and not rest.startswith("ই\u09df্য"):
                out.append("ي")
                i, last = i + 2, "c"
            elif rest[:2] in ("ইউ", "ইঊ") and last not in ("v", "ayn"):
                out += ["ي", free[rest[1]]]
                i, last = i + 2, "v"
            elif rest[0] == "\u09df":
                out.append("ي")
                i, last = i + 1, "c"
            elif rest[0] == "‘":
                out.append("ع")
                i, last = i + 1, "ayn"
            elif rest.startswith("’ই\u09df্য"):
                out += ["ء", "i"]
                i, last = i + 2, "c"
            elif rest[0] == "’":
                out.append("ء")
                i, last = i + 1, "half"
            elif rest[0] == "ই" and last in ("v", "i"):
                out.append("ي/ءi")  # a glide, or a hamza with kasra: settled against the phonemes
                i, last = i + 1, "i"
            elif rest[0] in "আইউঈঊ":
                key = "আ-" if rest.startswith("আ-") else rest[0]
                if last != "ayn":
                    out.append("ء/و" if key in ("উ", "ঊ") else "ء")
                out.append(free[key])
                i, last = i + len(key), "v"
            elif rest[0] in "ািীুূে":
                key = rest[:2] if rest[:2] in sign else rest[0]
                out.append(sign[key])
                i, last = i + len(key), "v"
            else:
                s, c = next((s, c) for s, c in cons if rest.startswith(s))
                out.append(c)
                i += len(s)
                if word.startswith("্" + s, i):
                    out.append(c)
                    i += 1 + len(s)
                last = "c"
    return out


def sounds(words, classes=None):
    """The units of an ayah flattened to the form the decoders give."""
    s = "".join(c * (2 if d else 1) + (v or "") for w in words for c, d, v in w)
    return "".join((classes or {}).get(c, c) for c in s)


def same_bangla(decoded, expected):
    pattern = "".join(
        "(?:" + "|".join(t.split("/")) + ")" if "/" in t else re.escape(t) for t in decoded
    )
    return re.fullmatch(pattern, expected) is not None


def build(ref):
    latin, bengali, problems = [[] for _ in range(114)], [[] for _ in range(114)], []
    for ayah in ref["ayahs"]:
        words = words_of(ayah)
        en, bn = [], []
        for text, units in zip(ayah["w"], words):
            if not set(text) & HARAKAT:  # the opening letters, read by name
                names = [LETTERS[c] for c in text.replace("ـ", "") if c in LETTERS]
                en.append(NBSP.join(n[0] for n in names))
                bn.append(NBSP.join(n[1] for n in names))
                continue
            w = english(units)
            if "".join(c for c in text if c.isalpha()).startswith("ٱلله"):
                w = w[0].upper() + w[1:]
            en.append(w)
            bn.append(bangla(units))
        spelled = [(u, t) for u, t in zip(words, ayah["w"]) if set(t) & HARAKAT]
        keep = [i for i, t in enumerate(ayah["w"]) if set(t) & HARAKAT]
        if keep:
            units = [u for u, _ in spelled]
            expect = sounds(units, {"ں": "ن"})
            got = decode_english(" ".join(en[i].lower() for i in keep))
            if got != expect:
                problems.append(("english", ayah["s"], ayah["a"], " ".join(en), got, expect))
            got_b = decode_bangla(" ".join(bn[i] for i in keep))
            # A doubled letter that ends an ayah has no vowel to lean on; Bangla writes it once.
            expect_b = sounds([[(c, d and v is not None, v) for c, d, v in u] for u in units], BANGLA_CLASS)
            if not same_bangla(got_b, expect_b):
                problems.append(("bangla", ayah["s"], ayah["a"], " ".join(bn), "".join(got_b), expect_b))
        for s, a, w in SAKT:
            if (s, a) == (ayah["s"], ayah["a"]):
                en[w - 1] += PAUSE
                bn[w - 1] += PAUSE
        assert all(" " not in w and w for w in en + bn), ayah
        assert len(en) == len(bn) == len(ayah["w"])
        latin[ayah["s"] - 1].append(" ".join(en))
        # One coding for the letter য় everywhere.
        bengali[ayah["s"] - 1].append(" ".join(bn).replace("\u09af\u09bc", "\u09df"))
    return latin, bengali, problems


def main():
    ref = json.load(open(sys.argv[1] if len(sys.argv) > 1 else DEFAULT_REF, encoding="utf-8"))
    latin, bengali, problems = build(ref)
    for p in problems[:12]:
        print("MISMATCH", *p, sep="\n  ")
    if problems:
        sys.exit(f"{len(problems)} ayah spellings do not decode to their phonemes; nothing written")
    for name, data in (("english", latin), ("bangla", bengali)):
        path = ROOT / f"assets/quran/pronunciation-{name}.json"
        path.write_text(json.dumps({"v": 1, "s": data}, ensure_ascii=False, separators=(",", ":")) + "\n", "utf-8")
        words = sum(len(a.split(" ")) for s in data for a in s)
        print(f"{path.relative_to(ROOT)}: {sum(map(len, data))} ayahs, {words} words, {path.stat().st_size / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
