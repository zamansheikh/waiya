# Publishing Waiya on Google Play

Everything Play Console asks for, in the order it asks. Version 1.0.0 (version code 1) was published on 10 December 2026; the updates after it are below.

## In this folder

| File | What it is |
|---|---|
| `listing.md` | App name, short and full description, release notes, category, store settings |
| `privacy-policy.md` | The privacy policy. Published at https://zamansheikh.github.io/waiya/privacy/ from `docs/privacy/index.html`, which `tools/make-site.py` writes from this file (with `docs/index.html`); never edit the HTML by hand |
| `console-answers.md` | Answers for Data safety, content rating, target audience, ads, advertising ID, app access |
| `icon-512.png` | Store icon, from `assets/icon/icon.png` |
| `feature-graphic.png` | Feature graphic |
| `screenshots/` | Eight phone screenshots |
| `tools/compose.py` | Draws the screenshots, feature graphic and icon from phone captures |
| `tools/make-site.py` | Writes the privacy policy page and the one-page site |

## The update to 1.1.2

`~/Desktop/waiya-playstore/waiya-1.1.2.aab`, version code 4, built on 24 December 2026 and signed with the same upload key.
Only how the page follows the reciter: package name, API levels, permissions and everything downloaded or sent are as before,
so no other answer in Play Console changes. Upload it to Production as a new release, with "Release notes for 1.1.2" from
`listing.md`.

## The update to 1.1.1

`~/Desktop/waiya-playstore/waiya-1.1.1.aab`, version code 3, built on 14 December 2026 and signed with the same upload key.
Only fixes to which words light while reciting. Package name, API levels and the three permissions are as before; nothing new
is downloaded or sent, so the privacy policy, Data safety, the content rating and the listing stay as they are.

1. Play Console, Waiya, **Production**, **Create new release**, and upload the bundle. It replaces 1.1.0 if that one is
   still in review or rolling out.
2. Paste "Release notes for 1.1.1" from `listing.md`.

## The update to 1.1.0

`~/Desktop/waiya-playstore/waiya-1.1.0.aab`, built on 13 December 2026 and signed with the same upload key. New in it: the
pronunciation under each word (`docs/PRONUNCIATION.md`) and Developer hidden from Settings. Version code 2, package name,
minimum and target API level, and the three permissions are as before; the practice mode is not in it. Nothing new is
downloaded or sent, so the privacy policy, Data safety and the content rating stay as they are.

1. Play Console, Waiya, **Production** (or Closed testing first), **Create new release**, and upload the bundle.
2. Paste "Release notes for 1.1.0" from `listing.md`.
3. Optional: paste the new full description from `listing.md` into the main store listing; it has one new line.

## Checked on the 1.0.0 bundle

Built with `flutter build appbundle --release` on 10 December 2026 and signed with the upload key (see below).

| | |
|---|---|
| Package name | `com.silifton.waiya` |
| Version | 1.0.0, version code 1 |
| Target API level | 36. Minimum 24 (Android 7.0) |
| ABIs | arm64-v8a, armeabi-v7a, x86_64. ONNX Runtime's 32-bit x86 library is left out on purpose (`android/app/build.gradle.kts`) |
| 16 KB page size | Every 64-bit library's LOAD segments are aligned to 16 KB or more (`llvm-readelf -l`), which is where Play asks for it; the 32-bit engine library is at 4 KB. The same since |
| Size | Bundle 150 MB with all three ABIs; Play serves one ABI, about 60 MB on a 64-bit ARM phone (the arm64 APK is 59.2 MB). ONNX Runtime is about half of it |
| Permissions | `RECORD_AUDIO`, `INTERNET`, `ACCESS_NETWORK_STATE` |
| Advertising ID permission | Not in the manifest |
| Listing text | Name 30 of 30 characters, short description 76 of 80, full description 2,229 of 4,000, release notes 263 of 500 |
| Graphics | Icon 512 x 512, feature graphic 1024 x 500, screenshots 1242 x 2208, none with transparency |

## Before you open Play Console

Things only you can do or decide.

1. **Back up the upload key.** `waiya-upload.jks` and `keystore.properties` are in `~/Documents/_Secrets/android-signing/waiya/` (Project Vault keeps `android/key.properties` paired with the second). Put a copy somewhere off this machine too. With Play App Signing this is only the upload key: Google keeps the key users' phones see, and Play support can register a new upload key if this one is lost.
2. **Decide the package name for good.** It is `com.silifton.waiya`. Play never lets a published package name change.

## Settled already

- **Published on Google Play** on 10 December 2026: https://play.google.com/store/apps/details?id=com.silifton.waiya. The README and the site link to it.
- **The upload key** was made on 10 December 2026 with `tools/make-upload-key.sh`: `CN=Silifton, O=Silifton, C=BD`, alias `upload`, valid until 2054, certificate SHA-256 `CE:91:08:6A:F9:E5:51:2A:C5:D8:39:A4:9A:64:11:DA:0D:1B:CB:B9:84:1C:3E:B2:0C:48:84:09:B5:AA:D6:0F`.
- **The signed bundle**: `~/Desktop/waiya-playstore/waiya-1.0.0.aab` (version 1.0.0, code 1), built from commit `25b3f93` on 10 December 2026, with ayah listening and without the practice mode, signed with that key (`keytool -printcert -jarfile` shows `CN=Silifton`). A new upload needs a higher version code: raise `version:` in `pubspec.yaml`.
- **The contact email** is hello@silifton.com: on the listing, in the privacy policy and on the site.
- **The recitations for listening** come from EveryAyah.com, which the app's owner reports permits this use (10 December 2026); keep that permission on record. Each ayah is downloaded when first played and cached; none is in the app or the repository. Credited on the Credits page and in `NOTICE.md`. (The earlier built-in sample recitation, which played a recording through the engine, was removed from the app on the same day; it is in the history at `b8e5c2b`.)
- **The model's licence.** The app downloads Tilawa's v3 listening model, released under CC BY 4.0 (upstream `docs/model-card.md`), which allows use in any app with attribution. The attribution, with the model's training sources, is on the app's Credits page and in `NOTICE.md`.
- **The engine's licence.** `@tilawa/core` is MIT; the Rust port keeps its copyright notice (`NOTICE.md`, Credits page).
- **Where the policy lives.** The repository is public (10 December 2026) and GitHub Pages serves `docs/` from `main`: the site at https://zamansheikh.github.io/waiya/ and the policy at https://zamansheikh.github.io/waiya/privacy/. `docs/.nojekyll` makes Pages serve the files as they are.
- **The name.** The app is not called Tilawa: Waiya is its own name, and its credits name Tilawa as the engine it is built on. tilawa.dev lists apps built on Tilawa at tilawa.dev/apps; asking to be listed is optional.

## Steps in Play Console

1. **Create the app.** Name `Waiya: Recite & Memorize Quran`, default language English (United States), App, Free. Accept the declarations.
2. **Store listing.** Paste the short and full description from `listing.md`. Upload `icon-512.png`, `feature-graphic.png` and the eight files in `screenshots/` as phone screenshots.
3. **Store settings.** Category Education, contact details and website (`https://zamansheikh.github.io/waiya/`) from the table in `listing.md`.
4. **Privacy policy.** `https://zamansheikh.github.io/waiya/privacy/`
5. **App content.** From `console-answers.md`: app access, ads, content rating, target audience, data safety, advertising ID, and No to the government, financial, health and news declarations.
6. **Upload the bundle** to a closed testing track first, as with gyotaku, with the release notes from `listing.md`. Accept Play App Signing: Play then keeps the signing key and yours is the upload key. Builds signed by Play will not install over ones built here, and the other way round.
7. **Before production**, try the Play-installed build on a phone: first launch downloads the model, a recitation is followed and a skipped ayah is marked, and listening to an ayah plays it (and, from ayah 1 of a surah, the Bismillah first).

## Not checked yet

- An older or low-end Android phone (only a Pixel 6 and emulators so far), and battery use over a long session.
- iPhone: the app runs on the iOS simulator; no real iPhone and no App Store kit yet.
