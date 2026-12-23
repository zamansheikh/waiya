# Play Store listing

Paste each block into the matching field in Play Console.

## App name (30 characters at most)

```
Waiya: Recite & Memorize Quran
```

## Short description (80 characters at most)

```
Recite the Quran aloud. Waiya follows each word and marks what you left out.
```

## Full description (4000 characters at most)

```
Recite the Quran aloud and Waiya follows along, word by word, on a page in the Uthmani script. When you skip an ayah, leave out a word, add one or say a different one, Waiya marks the place, so you know exactly what to revise.

Waiya (واعية) is made for hifz: memorizing the Quran and keeping it.

HOW IT WORKS

• Tap Recite and start anywhere. Waiya listens, finds the ayah you are on and opens that page.
• The word you are reciting glows, and the page moves with you.
• Choose a range of ayahs to memorize, and Waiya checks your recitation against it.
• When you stop, a summary shows your accuracy, how long you recited, and each mistake. Tap a mistake to see its place on the page.

HIFZ MODE

Turn on hifz mode and the words of your range are hidden. They appear only as you recite them, so you test your memory instead of reading. An ayah you skipped shows up in red where it belongs.

LISTEN BEFORE YOU RECITE

• Tap an ayah's number to hear it, or listen from there to the end of the surah.
• Repeat one ayah as many times as you need to learn it.
• Choose from 14 reciters, including Mishary Alafasy, Al-Husary (also in his slow teaching style), Al-Minshawi and Abdul Basit.

PRIVATE AND OFFLINE

• Waiya listens on your phone. Your voice is never recorded, stored or sent anywhere.
• No account, no ads, no tracking.
• After a one-time download of the listening model (25 MB, or 68 MB for the more careful Full model), Waiya follows your recitation without an internet connection. Listening to an ayah downloads it the first time; after that it plays offline too.

COMFORTABLE TO READ

• Pronunciation under every word, in English or Bangla letters, if you read Arabic slowly. Turn it on in Settings.
• Light and dark pages.
• Adjustable text size.
• Browse by surah or by juz, and continue where you stopped.

PLEASE NOTE

Waiya is a revision helper, not a replacement for a teacher. It can miss a mistake, or mark one you did not make, especially in a noisy room or with a quiet voice. It checks which words you recite, not the finer rules of tajweed.

CREDITS

Waiya follows your recitation with a port of the open-source Tilawa engine (MIT). The listening model is Tilawa's v3 model (CC BY 4.0). The Quran text is from the Tanzil Project. The recitations you can listen to are from EveryAyah.com. The full credits are in the app.
```

## Release notes for 1.1.2 (500 characters at most)

```
Smoother: when the first words you recite are found in many surahs, the page now stays still instead of jumping between them. It tells you several places match, and once Waiya is sure, it turns to the right ayah in one smooth step, with every word you said lit. Going to an ayah deep in a long surah is also much faster.
```

## Release notes for 1.1.1 (500 characters at most)

```
Fixed: every word you recite now lights up, also when you recite a surah other than the one on the page. When you move to another place in the middle of a recitation, the words you began with light up too, not only those after Waiya found the place. In long recitations no word in between stays dark, and a wrong first guess no longer leaves words lit.
```

## Release notes for 1.1.0 (500 characters at most)

```
New: pronunciation under every word, in English or Bangla letters, for anyone who reads Arabic slowly. Turn it on in Settings. In hifz mode it stays hidden with the word. Also: the page opens at the right ayah more reliably in long surahs, and the status bar is readable in Settings on light pages.
```

## Release notes for 1.0.0 (500 characters at most)

```
First release. Recite the Quran aloud and Waiya follows each word, marks skipped ayahs and words left out, and hides the page in hifz mode until you recite it. Listen to any ayah, or repeat it, in the voice of 14 reciters. Works offline after a one-time download.
```

## Store settings

| Field | Value |
|---|---|
| App or game | App |
| Category | Education (Books & Reference is the alternative) |
| Tags | Education, Books & Reference |
| Free or paid | Free |
| Contains ads | No |
| In-app purchases | No |
| Contact email | hello@silifton.com |
| Website | https://zamansheikh.github.io/waiya/ |
| Privacy policy URL | https://zamansheikh.github.io/waiya/privacy/ |
| Default language | English (United States) |

## Graphics in this folder

| File | Play Console field | Size |
|---|---|---|
| `icon-512.png` | App icon | 512 x 512, no transparency |
| `feature-graphic.png` | Feature graphic | 1024 x 500 |
| `screenshots/screenshot-01.png` to `08.png` | Phone screenshots | 1242 x 2208 |

The screens in the phone frames are captures of the 1.0.0 release build on a Pixel 6 (10 December 2026). The recitation screens (following, marks, hifz, summary, dark page) come from the same build run with the simulated engine (`--dart-define=WAIYA_FAKE_ENGINE=true`), which drives the real screens with scripted recitation instead of the microphone; the listening screen is real EveryAyah playback. `tools/compose.py` draws the frames and captions; the captures are not kept in the repository.
