<p align="center">
  <img src="docs/showcase/icon.png" width="112" alt="Waiya app icon: the letter ʿayn in gold on deep teal">
</p>

<h1 align="center">Waiya <sub>واعية</sub></h1>

<p align="center">
  <b>Recite the Quran aloud. Waiya follows you word by word, marks what you leave out,
  and hides the page until you have recited it.</b>
</p>

<p align="center">
  <a href="https://play.google.com/store/apps/details?id=com.silifton.waiya"><img src="https://img.shields.io/badge/Get%20it%20on-Google%20Play-0B4F4A?style=for-the-badge&logo=googleplay&logoColor=white" alt="Get it on Google Play" height="46"></a>
</p>

<p align="center">
  <a href="https://github.com/zamansheikh/waiya/actions/workflows/ci.yml"><img src="https://github.com/zamansheikh/waiya/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2ea44f" alt="MIT licence"></a>
  <a href="https://play.google.com/store/apps/details?id=com.silifton.waiya"><img src="https://img.shields.io/badge/Android-7.0%2B-3DDC84?logo=android&logoColor=white" alt="Android 7.0 and later"></a>
  <img src="https://img.shields.io/badge/iOS-in%20development-9aa0a6?logo=apple&logoColor=white" alt="iOS in development">
  <img src="https://img.shields.io/badge/Flutter-3.50-02569B?logo=flutter&logoColor=white" alt="Flutter 3.50">
  <img src="https://img.shields.io/badge/engine-Rust-b7410e?logo=rust&logoColor=white" alt="Rust engine">
  <img src="https://img.shields.io/badge/works-offline-0B4F4A" alt="Works offline">
</p>

<p align="center">
  <a href="https://play.google.com/store/apps/details?id=com.silifton.waiya">Google Play</a> ·
  <a href="#see-it-work">See it work</a> ·
  <a href="#features">Features</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#build-it-yourself">Build it</a> ·
  <a href="CONTRIBUTING.md">Contribute</a> ·
  <a href="https://zamansheikh.github.io/waiya/privacy/">Privacy</a>
</p>

![Waiya: recite the Quran aloud and Waiya follows each word](docs/showcase/banner.png)

Waiya is a free, open-source companion for **hifz**, memorizing the Quran. You recite out loud; it listens on your
phone, follows along on a page in the Uthmani script, and marks the words and ayahs you skip, add or change. Nothing you
recite leaves the phone.

The name is from 69:12, *"an ear that retains"* (أُذُنٌ وَاعِيَةٌ). It runs on a Rust port of the open-source
[Tilawa](https://github.com/yazinsai/tilawa) engine by yazinsai, with a Flutter app on top.

> **Get it on [Google Play](https://play.google.com/store/apps/details?id=com.silifton.waiya)**, free. It runs on Android 7.0 and later; the iOS build works on the simulator
> and has not yet been tried on an iPhone.

## See it work

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/showcase/follow.gif" width="260" alt="Waiya highlighting each word of Al-Fatihah as it is recited"><br>
      <sub><b>Following</b>: the word being recited glows and the page moves along.</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/showcase/hifz.gif" width="260" alt="Hifz mode revealing the words of Al-Baqarah as they are recited"><br>
      <sub><b>Hifz mode</b>: words appear as you recite them; one left out shows in red.</sub>
    </td>
  </tr>
</table>

<sub>Screen recordings of the app on a Pixel 6, driven by its practice mode (a scripted recitation through the real
screens), so they show what the app does without anyone's voice.</sub>

## Features

- **Start anywhere.** Tap Recite and begin from any ayah; Waiya finds your place in the Quran and opens that page.
- **Follows you word by word.** The word you are reciting glows, and the page keeps it in view.
- **Marks your mistakes.** A word left out, an extra word, a different word, or a skipped passage is marked on the page
  as soon as Waiya is sure of it, and listed when you stop.
- **Hifz mode.** Choose the ayahs you are memorizing and the page hides them; each word appears only as you recite it.
- **Listen before you recite.** Tap an ayah's number to hear it, play from there to the end of the surah, or repeat one
  ayah until you know it, in the voice of 14 reciters (recordings from [EveryAyah](https://everyayah.com)).
- **Read along in English or Bangla.** Turn on the pronunciation in Settings and each word shows how it is said, right
  under the Arabic ([how it is made and checked](docs/PRONUNCIATION.md)).
- **A summary when you stop:** accuracy, time, and every mistake, one tap from its place on the page.
- **Private and offline.** The listening model runs on the phone. No account, no ads, no analytics; after a one-time
  download (25 MB, or 68 MB for the Full model) it works without a connection.
- **Comfortable to read:** light and dark pages, adjustable text size, surahs and juz, and it remembers where you
  stopped.

## Screens

<table>
  <tr>
    <td><img src="docs/showcase/screen-01.jpg" alt="Home: recite from where you left off"></td>
    <td><img src="docs/showcase/screen-02.jpg" alt="Following word by word"></td>
    <td><img src="docs/showcase/screen-03.jpg" alt="A skipped passage marked on the page"></td>
    <td><img src="docs/showcase/screen-04.jpg" alt="Hifz mode hiding the page"></td>
  </tr>
  <tr>
    <td><img src="docs/showcase/screen-05.jpg" alt="Session summary with mistakes"></td>
    <td><img src="docs/showcase/screen-06.jpg" alt="Listening to an ayah"></td>
    <td><img src="docs/showcase/screen-07.jpg" alt="Dark page"></td>
    <td><img src="docs/showcase/screen-08.jpg" alt="Settings"></td>
  </tr>
</table>

## How it works

<p align="center"><img src="docs/showcase/how-it-works.png" width="900" alt="Microphone to signal processing, the listening model, the listener, then the tracker (where you are) and checker (what you missed), and on to the Flutter reader; everything but the reader is the Rust engine on the phone"></p>

Every 320 ms of audio goes through a small streaming speech model trained on Quran recitation (Tilawa's v3 model, int8,
run by ONNX Runtime). The **listener** turns its output into evidence of the sounds recited, the **tracker** matches
that against the whole Quran to know where you are, and the **checker** compares what you recited with the text to find
what was left out, added or changed. All of it runs on the phone, in Rust, called from Flutter through
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge).

The engine is a line-by-line port of [`@tilawa/core`](https://github.com/yazinsai/tilawa) 2.2.0 from TypeScript, and
it gives upstream's output exactly ([docs/PORT.md](docs/PORT.md)):

| Check | Result |
|---|---|
| Five real recitations, free and memorization, from raw audio and from recorded evidence | **20 of 20 identical** to upstream: every event in order, every mistake, both real skipped ayahs |
| The tracker, step by step | 10 recorded runs and 89 generated scenarios, 15,286 steps, every event identical |
| The listener's evidence | 937,037 numbers; the largest difference from upstream is 1.4 × 10⁻¹⁴ |
| Speed on a Pixel 6 | the whole engine at **7.5% of real time** (41.5 s of recitation in 3.1 s); the model alone 17.9 ms per 320 ms |

## Build it yourself

You need Rust (rustup), Flutter 3.50, `flutter_rust_bridge_codegen` 2.13.0, and the Android NDK (Android) or Xcode
(iOS). The app downloads its model on first launch; Android gets ONNX Runtime from Maven.

```bash
git clone https://github.com/zamansheikh/waiya.git && cd waiya
flutter run -d <device>
```

The Rust engine is compiled with optimizations even in debug builds, so a debug run listens at full speed.

For iOS, fetch ONNX Runtime once first: `tools/fetch-ort-ios.sh`. Without a microphone (or for screenshots), the
practice mode drives the same screens with a scripted recitation:
`flutter run --dart-define=WAIYA_FAKE_ENGINE=true`.

```bash
flutter analyze && flutter test               # the app
cargo test --release -p tilawa-engine         # the engine, against upstream
flutter_rust_bridge_codegen generate          # after changing rust/src/api
flutter build apk --release --split-per-abi   # about 59 MB for arm64
```

<details>
<summary><b>The command-line engine, and checking it against upstream</b></summary>

```bash
tools/fetch-ort.sh                            # ONNX Runtime for the Mac
tools/fetch-model.sh lite                     # the model, into models/
cargo run --release -p tilawa-cli -- bench models/lite
```

Upstream's own engine is the reference (`parity/`, needs Node and `npm install` there):

```bash
# Five real recitations, run through upstream's engine
parity/fetch-clips.sh && parity/make-golden.sh && node parity/steps.mjs
# The same through the Rust port: 20 end-to-end comparisons
cargo build --release -p tilawa-cli && parity/check-port.sh
```

</details>

<details>
<summary><b>On a phone: timings and a real recitation</b></summary>

- Model timings: `flutter test integration_test/model_test.dart -d DEVICE`.
- The whole engine on a real recitation with a skipped ayah: serve the clips with
  `(cd parity/clips && python3 -m http.server 8765)`, then
  `flutter test integration_test/engine_clip_test.dart -d DEVICE --dart-define=CLIP_HOST=<the Mac's LAN IP>`.
- If `pod install` fails with a Unicode error, run it with `LANG=en_US.UTF-8`. With Xcode 27,
  `flutter build ios --simulator` can fail with *Framework 'rust_lib_waiya' not found*; building for a named simulator
  (`flutter run -d`) works.

</details>

<details>
<summary><b>Project layout</b></summary>

| Path | What |
|---|---|
| `lib/` | The Flutter app: `reader/` (the page, following, hifz), `ui/` (home, settings, credits), `engine/` (the engine contract, the Rust adapter, practice mode, ayah listening) |
| `crates/tilawa-engine/` | The engine port: plain Rust, no FFI or Flutter |
| `crates/tilawa-ort/` | The ONNX Runtime backend (`ort` crate) |
| `crates/tilawa-cli/` | `tilawa bench`, `evidence`, `run`: the engine from the command line |
| `rust/` | `rust_lib_waiya`, the bridge crate the app calls (`rust/src/api/`) |
| `parity/` | Upstream's side of the comparison: the same input through onnxruntime-node |
| `upstream/` | The TypeScript source the port follows (`@tilawa/core` 2.2.0) |
| `tools/` | Download scripts, the icon (`make-icon.py`), the upload key (`make-upload-key.sh`) |
| `store/play/` | The Play Store listing, privacy policy, Console answers and graphics |
| `docs/` | The plan, porting notes and results; the website and privacy page (GitHub Pages) |
| `lib/src/rust/`, `rust/src/frb_generated.rs`, `rust_builder/` | Generated by flutter_rust_bridge |

</details>

Releasing to Google Play is described in [store/play/README.md](store/play/README.md).

## Contributing

Contributions are welcome: bug reports, recitation cases Waiya gets wrong, testing on more phones (and iPhones),
and code. See [CONTRIBUTING.md](CONTRIBUTING.md) to get started, and please follow the
[code of conduct](CODE_OF_CONDUCT.md).

If Waiya marked a mistake you did not make, or missed one you did, please
[open a recitation issue](https://github.com/zamansheikh/waiya/issues/new?template=recitation.yml) with the surah, ayah
and what you recited. Please don't attach recordings of your voice to public issues.

## Privacy

Waiya listens only while you are reciting, processes the sound on the phone, and never records, stores or sends it. It
connects to the internet only to download the model (from tilawa.dev) and, when you listen to an ayah, that ayah's
recitation (from everyayah.com). The full [privacy policy](https://zamansheikh.github.io/waiya/privacy/).

## Licence and credits

Waiya is released under the [MIT licence](LICENSE). It stands on the work of others:

- **[Tilawa](https://github.com/yazinsai/tilawa)** by yazinsai: the engine Waiya ports (MIT) and the v3 listening model
  (CC BY 4.0), trained on Tarteel's tlog and other open recitation datasets.
- **[Tanzil](https://tanzil.net)**: the Uthmani text of the Quran.
- **[EveryAyah](https://everyayah.com)**: the recitations you can listen to.
- **[ONNX Runtime](https://onnxruntime.ai)** by Microsoft (MIT) runs the model.
- **[Amiri and Amiri Quran](https://github.com/aliftype/amiri)** (SIL OFL) set the text.

Full notices are in [NOTICE.md](NOTICE.md) and on the app's Credits page.
