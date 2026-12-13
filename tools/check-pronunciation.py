#!/usr/bin/env python3
"""Checks the sounds behind the pronunciation against the Arabic text itself, word by word, for the whole Quran.

    python3 tools/check-pronunciation.py [path/to/ref-v3.json]

make-pronunciation.py spells upstream's phonemes. This script doesn't trust them: it reads the Uthmani text with its
marks and works out the sounds again from the rules of recitation (Hafs, connected, with a stop at the end of the
ayah), sharing no code with the phonemizer, and compares every word but the 30 made of opening letters, which are read
by name. Any difference fails the check.

The marks settle most of what is irregular too: alifs written and not read (a small circle above), ص read as s (a small
س above it), the small letters that are read, the softened hamza of 41:44. Two things the phonemes don't tell are spelled
by make-pronunciation.py from its own lists, IMALA and SAKT; this script checks that the text marks the first.
"""
import json
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_REF = str(ROOT / "parity/node_modules/@tilawa/core/assets/ref-v3.json")

FATHA, DAMMA, KASRA, SHADDA, SUKUN = "\u064e\u064f\u0650\u0651\u0652"
AN, UN, IN = "\u064b\u064c\u064d"
DAGGER, HAMZA_UP, HAMZA_LOW = "\u0670\u0654\u0655"
SILENT, STOP_ONLY = "\u06df\u06e0"  # an alif never read, and one read only when stopping
SMALL_WAW, SMALL_YAA, SMALL_HIGH_YAA, SMALL_NOON = "\u06e5\u06e6\u06e7\u06e8"
SMALL_SEEN, IMALA, TASHEEL = "\u06dc\u06ea\u06ec"
WASLA, TATWEEL = "\u0671\u0640"
HAMZAS = {"ء", "أ", "إ", "ؤ", "ئ"}
SHORT = {FATHA: "a", DAMMA: "u", KASRA: "i"}
TANWEEN = {AN: "a", UN: "u", IN: "i"}
LONG = {"a": "A", "i": "I", "u": "U"}


class Letter:
    """A letter of the text with the marks written on it."""

    def __init__(self, char):
        self.char, self.marks = char, ""

    def has(self, *marks):
        return any(m in self.marks for m in marks)


def letters_of(word):
    """Letters with their marks. Small letters that are read (ۥ ۦ ۨ, and a dagger alif) are letters of their own."""
    out = []
    for ch in word:
        if ch.isalpha() and ch not in (DAGGER, SMALL_WAW, SMALL_YAA, TATWEEL):
            out.append(Letter(ch))
        elif ch in (TATWEEL, DAGGER, SMALL_WAW, SMALL_YAA, SMALL_HIGH_YAA, SMALL_NOON):
            out.append(Letter(ch))
        else:
            out[-1].marks += ch
    return out


def read_word(word, starts, stops, following):
    """The sounds of a word by the rules: consonants, short vowels a i u, long A I U.

    `starts`: nothing is read before it (a hamzat wasl is sounded, and a shadda that joins it to the ayah before is not).
    `stops`: the reciter stops on it. `following`: the next word of the ayah, or "".
    A noon or tanween that the next letter settles is left as N, for settle().
    """
    L = letters_of(word)
    s = []
    before_wasl = following.startswith(WASLA)
    joined = following and letters_of(following)[0].has(SHADDA)
    vowel = lambda: s[-1] if s and s[-1] in "aiuAIU" else None

    def lengthen(v):
        if s and s[-1] == v:
            s[-1] = LONG[v]
        elif not (s and s[-1] == LONG[v]):
            s.append(LONG[v])

    i = 0
    while i < len(L):
        x, nxt = L[i], L[i + 1] if i + 1 < len(L) else None
        last = all(y.has(SILENT, STOP_ONLY) or (y.char in "اى" and not y.marks) for y in L[i + 1 :])
        c, m = x.char, x.marks
        i += 1
        if SILENT in m:
            continue
        if STOP_ONLY in m:
            if stops:
                lengthen("a")
            continue
        if c == "ا" and TASHEEL in m:  # ءَا۬عْجَمِىٌّ: a second hamza, read softly
            s += ["ء", "a"]
            continue
        if c == DAGGER and HAMZA_UP in m:  # فَٱدَّٰرَْٰٔتُمْ: the hamza's seat, not a long vowel
            s.append("ء")
            continue
        if c == WASLA:
            if starts and not s:
                s += ["ء", wasl_vowel(L, i)]
            continue
        if c == DAGGER or (c == TATWEEL and DAGGER in m and not x.has(HAMZA_UP, HAMZA_LOW)):
            lengthen("a")
            continue
        if c == SMALL_WAW:
            if stops and last and s[-2:-1] == ["ه"]:
                s.pop()  # the -hu of "his" loses its vowel at a stop
            else:
                lengthen("u")
            continue
        if c == SMALL_YAA:
            if x.has(FATHA):  # ءَاتَىٰنِۦَ ٱللَّهُ: a full yaa
                s += ["ي"] + ([] if stops and last else ["a"])
            elif stops and last and s[-2:-1] == ["ه"]:
                s.pop()
            else:
                lengthen("i")
            continue
        if c == SMALL_HIGH_YAA:
            seat = L[i - 2]
            if x.has(KASRA) or seat.char == TATWEEL and seat.has(KASRA):  # يُحْـِۧىَ, وَلِـِّۧىَ: a yaa with its own kasra
                s += ["ي"] * (2 if SHADDA in m + seat.marks else 1) + ["i"]
            else:
                lengthen("i")  # إِبْرَٰهِـۧمَ, ٱلنَّبِيِّـۧنَ
            continue
        if c == SMALL_NOON:
            s.append("ن")
            continue
        if c == TATWEEL and not x.has(HAMZA_UP, HAMZA_LOW):
            continue

        # Carriers of a long vowel: alif, and waw or yaa without a mark of their own.
        own = x.has(FATHA, DAMMA, KASRA, SUKUN, SHADDA, AN, UN, IN, HAMZA_UP, HAMZA_LOW)
        if c in "اىوي" and not own:
            if DAGGER in m:
                lengthen("a")
                continue
            if nxt is not None and nxt.char == DAGGER:
                continue  # ٱلصَّلَوٰةَ: the dagger alif is read, not its waw
            if c == "ا":
                if vowel() == "a":
                    lengthen("a")
                continue
            if c == "ى" or c == "ي":
                if vowel() == "i":
                    lengthen("i")
                elif vowel() == "a" and c == "ى":
                    lengthen("a")
                continue
            if c == "و" and vowel() == "u":
                lengthen("u")
            continue

        # A consonant.
        if c in HAMZAS or x.has(HAMZA_UP, HAMZA_LOW):
            k = "ء"
        elif c in "ىي":
            k = "ي"
        elif c == "و":
            k = "و"
        elif c == "ة":
            k = "ه" if stops and last else "ت"
        elif c == "ص" and SMALL_SEEN in m:
            k = "س"
        else:
            k = c
        v = next((SHORT[y] for y in m if y in SHORT), None)
        t = next((TANWEEN[y] for y in m if y in TANWEEN), None)
        if v is None and t is None and SUKUN not in m and SHADDA not in m:
            # Bare: the next letter takes it, or (noon) colours it.
            if k == "ن" and nxt is None:
                s.append("N")
                continue
            if SHADDA in nxt.marks if nxt is not None else joined and k != "ن":
                continue
            if k == "ن":
                s.append("N")
                continue
        s.append(k)
        if SHADDA in m and not (starts and len(s) == 1):
            s.append(k)
        if t is not None:
            if stops:
                if t == "a" and c != "ة":
                    s.append("A")
            else:
                s += [t, "N"]
        elif v is not None and not (stops and last and (nxt is None or nxt.char not in "اىو" + SMALL_WAW + SMALL_YAA)):
            s.append(v)
    if "".join(y.char for y in L).replace(WASLA, "").endswith(("لله", "للهم")):
        # The name of Allah is written without its long alif.
        for j in range(len(s) - 1, 0, -1):
            if s[j] == "ه" and s[j - 1] == "a":
                s[j - 1] = "A"
                break
    if before_wasl:
        if s[-1] in "AIU":
            s[-1] = s[-1].lower()
        elif s[-1] == "N":
            s[-1] = "ن"
            s.append("i")
    if stops:
        if s[-2:] == ["i", "ي"] and not any(y.has(SHADDA) for y in L[-2:]):
            s[-2:] = ["I"]
        if s[-2:] == ["u", "و"] and not any(y.has(SHADDA) for y in L[-2:]):
            s[-2:] = ["U"]
        if s[-1] == "N":
            s[-1] = "ن"
    return s


def wasl_vowel(L, i):
    """The vowel a hamzat wasl starts with: a for al-, u when the verb's third letter has an original damma, else i."""
    if L[i].char == "ل":
        return "a"
    third = [y for y in L[i:] if y.has(FATHA, DAMMA, KASRA)]
    return "u" if third and third[0].has(DAMMA) else "i"


def settle(words):
    """Joins the words: what a noon or tanween (N) becomes before the letter that follows it."""
    flat = [(c, w) for w, word in enumerate(words) for c in word]
    out = [[] for _ in words]
    for j, (c, w) in enumerate(flat):
        if c != "N":
            out[w].append(c)
            continue
        nxt = flat[j + 1][0] if j + 1 < len(flat) else None
        if nxt in ("ل", "ر", "ن", "م"):  # written doubled already
            continue
        if nxt in ("ي", "و"):  # idgham with ghunna: the next letter is doubled
            nw = flat[j + 1][1]
            out[nw].append(nxt)
            continue
        out[w].append("م" if nxt == "ب" else "ن")
    return out


def expected(ayah):
    """The ref's phonemes of each word, doubled letters written twice, noon and its ikhfa alike."""
    words, at, gem = [], 0, ayah["aux"]["gem"]
    for p in ayah["p"].split("|"):
        words.append([c for j, c in enumerate(p) for _ in range(2 if gem[at + j] == "1" else 1)])
        at += len(p) + 1
    return [["ن" if c == "ں" else c for c in w] for w in words]


def main():
    ref = json.load(open(sys.argv[1] if len(sys.argv) > 1 else DEFAULT_REF, encoding="utf-8"))
    different, total, imala = defaultdict(list), 0, []
    for ayah in ref["ayahs"]:
        text = ayah["w"]
        imala += [(ayah["s"], ayah["a"], i + 1) for i, w in enumerate(text) if IMALA in w]
        # The opening letters have no vowel marks: make-pronunciation.py reads them by name.
        opening = 0 if any(m in text[0] for m in (FATHA, DAMMA, KASRA, SUKUN, AN, UN, IN, SHADDA)) else 1
        text = text[opening:]
        read = []
        for i, word in enumerate(text):
            following = text[i + 1] if i + 1 < len(text) else ""
            read.append(read_word(word, i == 0 and not opening, i == len(text) - 1, following))
        for i, (mine, theirs) in enumerate(zip(settle(read), expected(ayah)[opening:])):
            total += 1
            if mine != theirs:
                at = (ayah["s"], ayah["a"], opening + i + 1)
                different[(text[i], "".join(mine), "".join(theirs))].append(at)
    print(f"{total} words read from the text; {sum(map(len, different.values()))} differ from the phonemes")
    for (word, mine, theirs), where in sorted(different.items(), key=lambda x: -len(x[1]))[:60]:
        print(f"  {len(where):5}  {word}  text: {mine}  phonemes: {theirs}  {where[:3]}")
    if different:
        sys.exit(1)
    if imala != [(11, 41, 6)]:
        sys.exit(f"the text marks an imala at {imala}; make-pronunciation.py's IMALA must say the same")


if __name__ == "__main__":
    main()
