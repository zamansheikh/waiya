# The pronunciation under each word

Waiya can write how each word is said right under it, in English or Bangla letters (Settings, off by default), for people
who read Arabic slowly. The Arabic text is never changed, and the pronunciation is a help for reading, not a replacement
for a teacher.

## Where it comes from

`tools/make-pronunciation.py` spells the phonemes in upstream's reference (`ref-v3.json`, from the Tanzil Uthmani text,
MIT), the same ones the engine listens for. They are the sounds of Hafs recitation with each ayah read on to its end and
stopped there. So what joins words is already in them: *min ba‘di* is written "mim ba‘di", *yakun lahu* "yakul lahoo".
The result is two files, `assets/quran/pronunciation-english.json` and `pronunciation-bangla.json`, word for word the same as
`quran.json`.

A consonant without a vowel of its own at the start of a word is written at the end of the word before it, as printed
copies do: "Bismil Laahir raḥmaanir raḥeem".

## How it was checked (13 December 2026)

1. **The spelling loses nothing.** The generator reads each spelled ayah back and must get its phonemes again: all 6,236
   ayahs, both scripts. Bangla writes some Arabic letters alike (ذ ز ظ as য, س ص as স, ح ه as হ); those are compared
   alike.
2. **The phonemes against the Arabic text.** `tools/check-pronunciation.py` works out the sounds again from the letters
   and marks of the text by the rules of recitation, sharing no code with the phonemizer. 77,403 words, 0 differences (the
   other 30 are the opening letters, read by name). Given a copy with 300 wrong sounds planted in it, it found all 300.
3. **Against two published transliterations**, quran.com's and Tanzil's, for comparison only; neither is in the app or
   this repository. Both have typing mistakes of their own, so what counts is where both differ from ours at the same
   place. There are 86 such places, all looked at: a stop against reading on, n written before w and y where it is not
   said, the article not joined to the word before it, or a mistake of theirs (22:37, 34:3, 6:32).

## Words with a rule of their own

The marks in the text settle most of these. `test/pronunciation_test.dart` pins 29 of them, so a change that breaks one
fails the tests.

| What | Where | Written |
|---|---|---|
| Imala: the long a leans to e | 11:41, the only one | majrēhaa, মাজরে-হা- |
| Sakt: a short pause without a breath | 18:1, 36:52, 75:27, 83:14 | an … after the word: "man… raaq", "bal… raana" |
| Tas-heel: a softened second hamza | 41:44 | a’a‘jamiyyuw |
| Ishmam: the lips round during the n | 12:11 | ta’mannaa; the rounding makes no sound and is not shown |
| ص read as س | 2:245, 7:69 | wayabsuṭu, basṭatan |
| ص read as ص | 52:37 (س is also allowed), 88:22 | muṣayṭiroon, bimuṣayṭir |
| Alifs read only at a stop | أَنَا, 18:38, 33:10, 33:66, 33:67, 76:4, 76:15 | "ana", "laakinna"; long at the end of an ayah |
| Alifs never read | 76:16, ثمودا, 18:23, 27:21, 9:47 and others | qawaareera, thamooda |
| Pronouns out of the pattern | 25:69, 39:7, 48:10, 18:63 | feehee, yarḍahu, ‘alayhul, ansaaneehu |
| One letter taken into the next | 77:20, 11:42, 5:28, 7:176 | nakhlukkum, yaabunayyar kam ma‘anaa |

The imala, the tas-heel and the ishmam are described at
[abouttajweed.com](https://www.abouttajweed.com/that_what_is_needed_for_hafs_part_3.htm), the four places of sakt at
[abouttajweed.com](https://www.abouttajweed.com/as-sakt.htm) and
[NU Online](https://nu.or.id/ilmu-al-quran/bacaan-saktah-dan-letak-letaknya-dalam-al-quran-hG10f), and the alifs at
[al-dirassa.com](https://al-dirassa.com/en/?p=8512).

## What it does not show

- **Stops inside an ayah.** The app's text has no pause marks, so every word is written as it is said when reading on. At a
  stop the last short vowel is dropped; the note in Settings says so.
- **How long a long vowel is held**, the hum of ghunna, or heavy and light letters.
- No teacher of recitation has reviewed it yet. A mistake anyone reports should be fixed in the generator, with a test.
