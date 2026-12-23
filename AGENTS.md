# Project notes for coding agents

Waiya (واعية): a Flutter app for Android and iOS on a Rust port of the Tilawa recitation engine (`@tilawa/core` 2.2.0,
github.com/yazinsai/tilawa). Read `README.md` and `docs/PLAN.md` first; this file is what they don't say.

## How it is put together

- `crates/tilawa-engine/` is the port. It knows nothing about Flutter, FFI or the microphone, so it can be tested with
  plain `cargo test` and driven by a CLI.
- `rust/` (`rust_lib_waiya`) is the bridge crate. `rust/src/api/` is the whole surface the app sees; keep it thin.
- `crates/tilawa-ort/` is the only crate that knows ONNX Runtime. Its `build.rs` links UIKit and Network on iOS, which
  Microsoft's static iOS build needs and `ort` doesn't link.
- `lib/src/rust/`, `rust/src/frb_generated.rs` and `rust_builder/` are generated. Never edit them; run
  `flutter_rust_bridge_codegen generate` after changing `rust/src/api`. The one exception is
  `rust_builder/ios/rust_lib_waiya.podspec`: its ONNX Runtime lines (vendored xcframework, `ORT_IOS_XCFWK_PATH`,
  frameworks, no x86_64 simulator, iOS 15.1) are ours. Keep them if the builder is ever regenerated.
- ONNX Runtime is 1.30.0 everywhere, upstream's version: `tools/fetch-ort.sh` (Mac), `tools/fetch-ort-ios.sh` (iOS,
  from NuGet, since the CocoaPod's host is down), `android/app/build.gradle.kts` (Maven), `parity/package.json`. Change
  them together.
- The upstream fork is `zamansheikh/tilawa` (identical to `yazinsai/tilawa` on 9 December 2026). Port from
  `packages/tilawa-core/src` at the commit in `UPSTREAM_ENGINE_COMMIT` (`crates/tilawa-engine/src/lib.rs`).

## Measuring and comparing

- Compare with upstream on the Mac, on one thread: Rust and onnxruntime-node agree bit for bit there. Other CPUs and
  thread counts change the last digits (`docs/PHASE0.md`).
- The Android emulators `pixel6`, `dl_pk_a` and `dl_pk_b` belong to other projects; this one has `waiya_test`
  (`emulator -avd waiya_test -no-window -no-audio -port 5580`). On it, a ring around the app's icon is the launcher
  marking a suggested app, not part of the icon.

## Testing on devices

- The app uses the Rust engine; `--dart-define=WAIYA_FAKE_ENGINE=true` swaps in the simulated one
  (`lib/engine/fake_engine.dart`) for screenshots and demos.
- Emulators and simulators have no usable microphone. `integration_test/engine_clip_test.dart` feeds a real recitation
  (served from `parity/clips` by `python3 -m http.server 8765`) through the same bridge calls the microphone uses.
- `rust/src/host.rs` owns the loaded engine and the per-recitation sessions; `rust/src/api/` is only what Dart sees
  (flutter_rust_bridge exposes every public item it finds there).

## Pronunciation

- `assets/quran/pronunciation-{english,bangla}.json` are generated: change `tools/make-pronunciation.py`, never the files,
  then run `python3 tools/check-pronunciation.py` and `flutter test test/pronunciation_test.dart`. Both scripts read
  `ref-v3.json` from `parity/node_modules` (`npm install` in `parity/`). `docs/PRONUNCIATION.md` says how it was verified and
  lists the words with rules of their own. It is the Quran: nothing is guessed, and every correction gets a test.
- Developer is in Settings only in debug builds, or after seven taps on the version in About. `lib/version.dart` repeats
  the version in `pubspec.yaml`; a test keeps them the same.

## Highlighting

- Every surah counts its words from 0 (`SurahLayout`), so a word widget must compare what it listens to, not its index, to
  know the page changed (`_WordViewState.didUpdateWidget`). `test/reader_follow_test.dart` recites one surah with another
  on the page.
- The page moves only on a `locked` position (`ReaderController._onPosition`). While several places fit, a guess may light
  words already on screen, once, and nothing else (`_onGuess`). On 343 real recitations (24 December 2026) the first
  locked surah was always the right one; every rule tried for moving sooner turned to a wrong surah in some of them.
- Going far is a page turn (`_holdPage`, `_turnTo` in `reader_screen.dart`): a picture of the old page stands in until the
  new one has found its place. The list is laid out from the target paragraph (`_center`), never scrolled to by jumping,
  which builds every word on the way.
- `crates/tilawa-engine/src/lookback.rs` is the one engine module that is not a port (`docs/PORT.md`, "Beside the port").
  Keep such additions out of the engine's events, or the parity check stops meaning anything.

## Names

- The app is Waiya: `com.silifton.waiya` on both platforms, Dart package `waiya`, bridge crate `rust_lib_waiya`.
- The engine crates keep `tilawa-*` (`tilawa-engine`, `tilawa-ort`, `tilawa-cli`): they are a port of the Tilawa
  engine, and the name says where the code comes from. Don't call the app Tilawa anywhere users see it.

## Porting rules

The full list is in `docs/PLAN.md`. The ones that break parity silently:

- TypeScript `number` is f64; `Float32Array` is f32. Never change one into the other.
- `Math.round` is `js::math_round`, never `f64::round`.
- Sorts are stable (`sort_by`). Where iteration order is observed, use `IndexMap`, never `HashMap`.
- Translate first, keeping upstream's names and structure; a doc comment names the upstream file or function.
  Optimise only after the parity check passes.

## Rules

- **Nothing leaves the phone.** The only network use is downloading the model and the reference from tilawa.dev (or a
  mirror) and, when the user listens to an ayah, its recitation from everyayah.com (`lib/engine/ayah_audio.dart`). No
  analytics, accounts or ads. The privacy policy
  (`store/play/privacy-policy.md`) and Play's Data safety answers (`store/play/console-answers.md`) say so: a change
  here changes them too.
- **Never commit recordings** of anyone's recitation, ours included. Parity clips live outside the repo.
- **Keep upstream's credit.** `NOTICE.md` carries upstream's MIT notice and the model's CC BY 4.0 attribution; the
  Credits page (`lib/ui/about_pages.dart`) shows both. A new model or data source needs its credit in both places.
- **The release key never enters the repository.** `android/key.properties` and `*.jks` are gitignored; the key lives in
  `~/Documents/_Secrets/android-signing/waiya/`. Never print the properties file.
