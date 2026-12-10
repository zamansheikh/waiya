# Contributing to Waiya

Thank you for helping. Waiya is a small project, and every kind of help counts: a clear bug report, a recitation case it
gets wrong, a test on a phone we don't have, or code.

Please be kind and patient with each other; see the [code of conduct](CODE_OF_CONDUCT.md).

## Reporting problems

- **The app misbehaves** (a crash, a screen that looks wrong, a setting that doesn't stick):
  [open a bug report](https://github.com/zamansheikh/waiya/issues/new?template=bug.yml) with your phone, Android or iOS
  version, the app version (Settings → About Waiya) and the steps to see it.
- **Waiya heard you wrong**: it marked a mistake you didn't make, missed one you did, or lost your place:
  [open a recitation issue](https://github.com/zamansheikh/waiya/issues/new?template=recitation.yml) with the surah and
  ayahs, what you recited, and what Waiya showed. **Please don't attach recordings of your voice to public issues**; if
  a recording would help, say so in the issue and we will find a private way.
- **A security problem**: please don't open an issue; see [SECURITY.md](SECURITY.md).

## Working on the code

You need Rust (rustup), Flutter 3.50, `flutter_rust_bridge_codegen` 2.13.0, and the Android NDK or Xcode. The
[README](README.md#build-it-yourself) has the commands. Before you send a change:

```bash
dart format <the Dart files you changed>          # 120 columns, set in analysis_options.yaml
flutter analyze && flutter test
cargo test --release -p tilawa-engine
```

The Rust engine is laid out by hand to follow upstream's TypeScript line by line, which makes the two easy to compare,
so please don't run `cargo fmt` over it; keep lines within 120 characters.

Some ground rules, from [AGENTS.md](AGENTS.md):

- **The engine follows upstream exactly.** `crates/tilawa-engine` is a port of `@tilawa/core` 2.2.0, and its output must
  stay identical to upstream's. Read [docs/PORTING.md](docs/PORTING.md) before changing it, and run the end-to-end
  comparison (`parity/check-port.sh`, see the README) after: it must still report 20 of 20 identical. Improvements to
  the recognition itself belong upstream, in [Tilawa](https://github.com/yazinsai/tilawa).
- **Nothing leaves the phone.** No analytics, accounts, ads or new network calls. A change to what the app downloads
  must also change the privacy policy (`store/play/privacy-policy.md`, then `python3 store/play/tools/make-site.py`) and
  the Play Data safety answers (`store/play/console-answers.md`).
- **Never commit recordings** of anyone's recitation, yours included. Test clips are downloaded by
  `parity/fetch-clips.sh` and stay out of git.
- **The Quran text is not to be altered.** It comes from Tanzil, verbatim (`assets/quran/`).
- **Credit what you add.** A new model, dataset, font or recording source needs its credit in `NOTICE.md` and on the
  Credits page (`lib/ui/about_pages.dart`).
- **Generated code** (`lib/src/rust/`, `rust/src/frb_generated.rs`) is regenerated with
  `flutter_rust_bridge_codegen generate`, never edited by hand.

## Pull requests

- Keep each pull request to one change, and say in its description what it changes and how you checked it (on which
  phone, with which tests).
- Add or update tests with the change: widget tests in `test/`, engine tests in `crates/tilawa-engine/tests/`.
- CI runs the analyzer and both test suites on every pull request.
- By contributing, you agree that your contribution is released under the project's [MIT licence](LICENSE).
