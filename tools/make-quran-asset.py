#!/usr/bin/env python3
"""Builds the Quran text and surah list the app displays.

    python3 tools/make-quran-asset.py [path/to/ref-v3.json]

Reads upstream's reference (@tilawa/core assets/ref-v3.json: Uthmani text from Tanzil, tanzil.net, "verbatim, with
attribution") and writes assets/quran/quran.json and assets/quran/surahs.json.

Word indices MUST stay identical to ref-v3's `w` lists: the engine reports WordRef(surah, ayah, word) counted from 1
in that list. quran.json is {"v":1,"s":[surah][ayah] -> words joined by one space}; no word contains a space (asserted).
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_REF = "/Users/zamansheikh/Documents/silifton/waiya/parity/node_modules/@tilawa/core/assets/ref-v3.json"

# Arabic | transliteration | English meaning
NAMES = """الفاتحة|Al-Fatihah|The Opening
البقرة|Al-Baqarah|The Cow
آل عمران|Ali 'Imran|Family of Imran
النساء|An-Nisa|The Women
المائدة|Al-Ma'idah|The Table Spread
الأنعام|Al-An'am|The Cattle
الأعراف|Al-A'raf|The Heights
الأنفال|Al-Anfal|The Spoils of War
التوبة|At-Tawbah|The Repentance
يونس|Yunus|Jonah
هود|Hud|Hud
يوسف|Yusuf|Joseph
الرعد|Ar-Ra'd|The Thunder
إبراهيم|Ibrahim|Abraham
الحجر|Al-Hijr|The Rocky Tract
النحل|An-Nahl|The Bee
الإسراء|Al-Isra|The Night Journey
الكهف|Al-Kahf|The Cave
مريم|Maryam|Mary
طه|Taha|Ta-Ha
الأنبياء|Al-Anbiya|The Prophets
الحج|Al-Hajj|The Pilgrimage
المؤمنون|Al-Mu'minun|The Believers
النور|An-Nur|The Light
الفرقان|Al-Furqan|The Criterion
الشعراء|Ash-Shu'ara|The Poets
النمل|An-Naml|The Ant
القصص|Al-Qasas|The Stories
العنكبوت|Al-'Ankabut|The Spider
الروم|Ar-Rum|The Romans
لقمان|Luqman|Luqman
السجدة|As-Sajdah|The Prostration
الأحزاب|Al-Ahzab|The Combined Forces
سبأ|Saba|Sheba
فاطر|Fatir|Originator
يس|Ya-Sin|Ya Sin
الصافات|As-Saffat|Those Ranged in Ranks
ص|Sad|The Letter Sad
الزمر|Az-Zumar|The Troops
غافر|Ghafir|The Forgiver
فصلت|Fussilat|Explained in Detail
الشورى|Ash-Shura|The Consultation
الزخرف|Az-Zukhruf|The Ornaments of Gold
الدخان|Ad-Dukhan|The Smoke
الجاثية|Al-Jathiyah|The Crouching
الأحقاف|Al-Ahqaf|The Wind-Curved Sandhills
محمد|Muhammad|Muhammad
الفتح|Al-Fath|The Victory
الحجرات|Al-Hujurat|The Rooms
ق|Qaf|The Letter Qaf
الذاريات|Adh-Dhariyat|The Winnowing Winds
الطور|At-Tur|The Mount
النجم|An-Najm|The Star
القمر|Al-Qamar|The Moon
الرحمن|Ar-Rahman|The Beneficent
الواقعة|Al-Waqi'ah|The Inevitable
الحديد|Al-Hadid|The Iron
المجادلة|Al-Mujadila|The Pleading Woman
الحشر|Al-Hashr|The Exile
الممتحنة|Al-Mumtahanah|She That Is To Be Examined
الصف|As-Saff|The Ranks
الجمعة|Al-Jumu'ah|Friday
المنافقون|Al-Munafiqun|The Hypocrites
التغابن|At-Taghabun|Mutual Disillusion
الطلاق|At-Talaq|Divorce
التحريم|At-Tahrim|The Prohibition
الملك|Al-Mulk|The Sovereignty
القلم|Al-Qalam|The Pen
الحاقة|Al-Haqqah|The Reality
المعارج|Al-Ma'arij|The Ascending Stairways
نوح|Nuh|Noah
الجن|Al-Jinn|The Jinn
المزمل|Al-Muzzammil|The Enshrouded One
المدثر|Al-Muddaththir|The Cloaked One
القيامة|Al-Qiyamah|The Resurrection
الإنسان|Al-Insan|The Human
المرسلات|Al-Mursalat|Those Sent Forth
النبأ|An-Naba|The Tidings
النازعات|An-Nazi'at|Those Who Drag Forth
عبس|'Abasa|He Frowned
التكوير|At-Takwir|The Overthrowing
الانفطار|Al-Infitar|The Cleaving
المطففين|Al-Mutaffifin|The Defrauding
الانشقاق|Al-Inshiqaq|The Sundering
البروج|Al-Buruj|The Mansions of the Stars
الطارق|At-Tariq|The Nightcomer
الأعلى|Al-A'la|The Most High
الغاشية|Al-Ghashiyah|The Overwhelming
الفجر|Al-Fajr|The Dawn
البلد|Al-Balad|The City
الشمس|Ash-Shams|The Sun
الليل|Al-Layl|The Night
الضحى|Ad-Duha|The Morning Hours
الشرح|Ash-Sharh|The Relief
التين|At-Tin|The Fig
العلق|Al-'Alaq|The Clot
القدر|Al-Qadr|The Power
البينة|Al-Bayyinah|The Clear Proof
الزلزلة|Az-Zalzalah|The Earthquake
العاديات|Al-'Adiyat|The Courser
القارعة|Al-Qari'ah|The Calamity
التكاثر|At-Takathur|Rivalry in World Increase
العصر|Al-'Asr|The Declining Day
الهمزة|Al-Humazah|The Traducer
الفيل|Al-Fil|The Elephant
قريش|Quraysh|Quraysh
الماعون|Al-Ma'un|Small Kindnesses
الكوثر|Al-Kawthar|Abundance
الكافرون|Al-Kafirun|The Disbelievers
النصر|An-Nasr|Divine Support
المسد|Al-Masad|The Palm Fibre
الإخلاص|Al-Ikhlas|Sincerity
الفلق|Al-Falaq|The Daybreak
الناس|An-Nas|Mankind""".split("\n")

# Tanzil's classification (quran-data.js): these 28 are Medinan, the other 86 Meccan.
MEDINAN = {2, 3, 4, 5, 8, 9, 13, 22, 24, 33, 47, 48, 49, 55, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 76, 98, 99, 110}

JUZ_STARTS = [(1, 1), (2, 142), (2, 253), (3, 93), (4, 24), (4, 148), (5, 82), (6, 111), (7, 88), (8, 41),
              (9, 93), (11, 6), (12, 53), (15, 2), (17, 1), (18, 75), (21, 1), (23, 1), (25, 21), (27, 56),
              (29, 46), (33, 31), (36, 28), (39, 32), (41, 47), (46, 1), (51, 31), (58, 1), (67, 1), (78, 1)]

KNOWN = {1: 7, 2: 286, 3: 200, 9: 129, 18: 110, 36: 83, 55: 78, 67: 30, 112: 4, 114: 6}


def main():
    ref = Path(sys.argv[1] if len(sys.argv) > 1 else DEFAULT_REF)
    ayahs = json.loads(ref.read_text())["ayahs"]
    assert len(ayahs) == 6236
    assert len(NAMES) == 114 and len(MEDINAN) == 28
    text = [[] for _ in range(114)]
    for x in ayahs:
        s, a, w = x["s"], x["a"], x["w"]
        assert a == len(text[s - 1]) + 1, (s, a)
        assert all(w) and all(" " not in t for t in w), (s, a)
        text[s - 1].append(" ".join(w))
    for s, n in KNOWN.items():
        assert len(text[s - 1]) == n, (s, len(text[s - 1]), n)
    out = ROOT / "assets" / "quran"
    out.mkdir(parents=True, exist_ok=True)
    (out / "quran.json").write_text(json.dumps({"v": 1, "s": text}, ensure_ascii=False, separators=(",", ":")))
    surahs = []
    for i, line in enumerate(NAMES, 1):
        ar, tr, en = line.split("|")
        surahs.append({"n": i, "ar": ar, "tr": tr, "en": en, "ayahs": len(text[i - 1]),
                       "place": "Medinan" if i in MEDINAN else "Meccan"})
    juz = [{"juz": i + 1, "surah": s, "ayah": a} for i, (s, a) in enumerate(JUZ_STARTS)]
    assert len(juz) == 30
    (out / "surahs.json").write_text(
        json.dumps({"surahs": surahs, "juz": juz}, ensure_ascii=False, separators=(",", ":")))
    print("ok:", sum(len(s) for s in text), "ayahs;", ref)


if __name__ == "__main__":
    main()
