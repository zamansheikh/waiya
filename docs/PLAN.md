# Plan: Waiya, a Flutter app on a Rust port of the Tilawa engine

Written 9 December 2026. Phases 0–4 are done (10 December): [PHASE0.md](PHASE0.md) and [PORT.md](PORT.md). Phase 5 has
begun: on a Pixel 6 the whole engine runs at 7.5% of real time and follows a live recitation (PORT.md). Still to do: a
2020 mid-range phone, an iPhone, battery and memory.

## Goal

An Android and iOS app that follows Quran recitation word by word and flags memorization mistakes (wrong, missed and
extra words, skipped passages), fully offline. It runs on a Rust port of the Tilawa engine, [`@tilawa/core`
2.2.0](https://github.com/yazinsai/tilawa) by yazinsai, with a Flutter UI on top.

## What Rust speeds up, and what it doesn't

Upstream measured one session on a desktop (Apple M4, Node, 1.0 models). The work splits about in half:

| Part | Real-time factor | Runs on |
|---|---|---|
| The ONNX model (the listener) | 0.026 | ONNX Runtime, a C++ library |
| Everything else: fbank features, tracker, checker | 0.029 | the engine's own code, ~11,500 lines of TypeScript |

- The model half runs on the same ONNX Runtime whether the caller is JavaScript or Rust, so Rust does not make it
  faster.
- The other half is plain code, and that is where Rust wins: it is compiled, has no garbage-collector pauses, and
  JavaScript on iOS runs without a JIT, so the gap is widest on iPhones.
- The cost is that we own a port. Every engine change upstream has to be ported too (see "Keeping up with upstream").

## Architecture

```
lib/  Flutter app        screens, mushaf page, word highlight, mistakes, model download
  │   record package:    microphone → PCM16, 16 kHz, mono
  │   flutter_rust_bridge 2.13:   push_audio(bytes) →    ← Stream<Event>
rust/  rust_lib_waiya    the bridge: session handles, one worker thread per session, events to a StreamSink
  │
crates/tilawa-engine     the port: no FFI, no Flutter, no microphone
  ├─ runtime   resampler, fbank, SNR, listener (streaming Zipformer, greedy CTC, v2 heads)
  ├─ engine    reference index (ref-v3), tracker, checker, events (schema v1)
  ├─ model     manifest, registry, download with sha256 check, cache, 200 MiB budget
  └─ InferenceBackend trait
crates/tilawa-ort        the backend: ONNX Runtime 1.30.0 through the ort crate
crates/tilawa-cli        `tilawa bench` now; WAV in, events JSON out later, for the parity check
parity/                  Node script: the same scenarios through @tilawa/core 2.2.0, JSON out
```

Decisions:

- **Microphone in Flutter.** The `record` package streams PCM16 at 16 kHz mono; Dart sends it to Rust in chunks of
  about 100 ms. That is 32 KB a second, which costs nothing over FFI. Capturing in Rust (cpal/oboe) is a later option
  only if latency needs it.
- **The engine runs on its own Rust thread.** Dart never waits on inference. Events reach Dart through a StreamSink as
  typed classes.
- **Events keep upstream's v1 schema field for field** (serde), so the CLI's JSON can be compared directly with
  upstream's output.
- **Models and reference are downloaded on first launch** (decided 9 December) from `https://tilawa.dev/v3/`
  (immutable files, sha256 in the registry) and kept in the app's support folder. Phones default to the `lite` model (25 MB), as upstream's React Native
  build does; `full` (68 MB) is a setting.

## ONNX Runtime on phones

Settled in phase 0 ([PHASE0.md](PHASE0.md)). ONNX Runtime 1.30.0 everywhere, the version upstream uses:

- **Android:** the `onnxruntime-android` AAR from Maven, loaded by name (`ort` with `load-dynamic`), as gyotaku-android
  does.
- **iOS:** Microsoft's static `onnxruntime.xcframework`, taken from their NuGet package because the CocoaPod's download
  host is down (`tools/fetch-ort-ios.sh`), linked into the Rust library. The app needs iOS 15.1 and has no Intel
  simulator slice.
- **Desktop:** Microsoft's release dylib (`tools/fetch-ort.sh`), for the CLI and the parity check.
- **tract was tried and rejected:** its numbers drift from ONNX Runtime's far past what parity allows.

## Porting rules

These rules are what keep the port's output identical to upstream's.

1. **Translate faithfully first.** File by file, function by function, with upstream's names, order and structure.
   Optimise only once parity holds.
2. **Keep number types.** A TypeScript `number` is an f64 in Rust; a `Float32Array` is f32. Swapping them changes
   results.
3. **Keep JavaScript's semantics** (helpers in `crates/tilawa-engine/src/js.rs`):
   - `Math.round` rounds halves toward +∞: use `js::math_round`, never `f64::round`.
   - `Array.prototype.sort` is stable: use `sort_by`, never `sort_unstable_by`.
   - Objects and Maps iterate in insertion order: use `IndexMap` wherever order is observed, never `HashMap`.
   - `Math.floor` division and `x | 0` truncation need explicit equivalents.
4. **`exp` and `log` may differ from V8's in the last bit.** Upstream's own parity test already allows evidence floats
   (probabilities, confidences, log-probs) to differ by up to 2e-4. Everything else must match exactly: events,
   mistakes, phonemes, ids and frame counts.
5. **Port from `packages/tilawa-core/src` at the pinned commit**, not from the research packages. The pin is
   `c5010b95a60acb1099fa03207bbfaefb438f8ed6`, the one `@tilawa/core` 2.2.0 ships.
6. **Leave out for now:** `report/` (opt-in problem reports, 1,384 lines) and the web and Node loaders.

## Checking the port

- Upstream has parity scenarios (`test/fixtures/parity/scenarios.ts`) with a tiny fixture model: audio pushed in
  several chunk sizes, an input at another sample rate, and synthetic evidence with wrong-word edits that exercise the
  checker.
- `parity/` runs those scenarios through `@tilawa/core` 2.2.0 from npm with onnxruntime-node and writes JSON.
  `tilawa-cli` runs the same scenarios through the port and writes JSON. A comparer applies upstream's rule: exact,
  except non-integer evidence floats within 2e-4.
- Real recitation too: public-domain recitations (for example `fawazahmed0/quran-audio`, CC0) and our own recordings,
  run with the real `lite` and `full` models. Recordings stay out of git.
- Each layer gets its own check: listener evidence, then tracker positions, then checker mistakes.

## Phases

| Phase | What | Upstream lines | Done when |
|---|---|---|---|
| 0. Spikes (**done** on the Mac, the Android emulator and the iPhone simulator; real phones still to measure) | The `lite` model through ort from Rust via the bridge, in the app on Android and iOS. A tract trial. A `record` PCM stream reaching Rust. | – | The model runs on both platforms; milliseconds per window measured |
| 1. Listener (**done**) | `audio.ts` (resampler), `fbank.ts`, `snr.ts`, `listener.ts`, `gap-decode.ts`, `ctc.ts`, the model manifest, registry and download | ~1,500 | Evidence matches upstream on the scenarios and on real clips |
| 2. Reference and tracker (**done**) | `reference.ts`, `tracker.ts` (2,594) and what it uses: `fuzzy`, `local`, `multihead`, `slot-spans`, `noisy-channel`, `gating`, `hypotheses`, `parallel-phrases`, `seam-*`, `mushaf-marks`, `formula-slots`, `madd-drops`, `duration`, `disambiguation` | ~5,000 | Position events match |
| 3. Checker and session (**done**: 20 of 20 end-to-end runs identical to upstream) | `checker.ts` (2,955), `checker-lexical`, `checker-swap-tail`, `pronunciation`, `ayah-ledger`, `events`, both session files and the policy | ~4,500 | Every upstream parity scenario passes |
| 4. App (**done**; on the real engine on the emulator and simulator) | Built alongside phases 1–3 against a fake event stream: model download with progress, free recitation, memorization of a chosen passage, a mushaf page that follows the reciter, the mistakes list, a lite/full setting, a credits page | – | Works end to end on the real engine |
| 5. Devices | Upstream's target floor: a 2020 mid-range Android phone (Snapdragon 7xx, 4 GB) and iPhone XR/11. Real-time factor, memory, battery, time to first warning | – | Real time with headroom on the floor devices |

Rough time, one person: phase 0 about a week, phase 1 one to two weeks, phases 2 and 3 two to three weeks each,
phase 5 one to two weeks. Phases 2 and 3 are the bulk of the work, and most of their time goes into chasing parity
differences, not typing.

## Keeping up with upstream

- The port follows a tagged upstream release (`UPSTREAM_ENGINE_COMMIT` in `crates/tilawa-engine/src/lib.rs`).
- When a release moves the pin, `git diff <old pin>..<new pin> -- packages/tilawa-core/src/engine
  packages/tilawa-core/src/runtime` in the fork (`zamansheikh/tilawa`) is the work list. Port each hunk, regenerate
  the parity output with the new release, and run the comparison again.
- A release that only changes model files needs only the registry updated.

## Risks

1. **ONNX Runtime on iOS.** Solved in phase 0, but it depends on Microsoft's NuGet package until the CocoaPod host
   comes back.
2. **Subtle parity misses in the tracker and checker.** The porting rules and the per-layer checks are the defence.
3. **Phone speed.** The model takes 1.5–2.5% of real time on the Mac, the Android emulator and the iPhone simulator;
   real phones are still to measure.
4. **Product limits upstream:** fast recitation (hadr) and children's voices aren't supported. Those are model limits,
   not something the port can fix.
5. **Licences.** Upstream's code is MIT: keep its notice (`NOTICE.md`). The models are trained on datasets under
   CC-BY-4.0 (Tarteel's tlog among them), MIT, CC0 and Apache-2.0, so the app needs a credits page.
6. **Swift Package Manager.** Flutter 3.50 warns that the bridge plugin (`rust_builder`, CocoaPods only) does not
   support Swift Package Manager and that this will become an error. Watch flutter_rust_bridge releases for it.

## Decisions

- **Model:** downloaded on first launch, not shipped in the app (9 December).
- **Licence:** MIT (9 December). Upstream's MIT notice stays in `NOTICE.md`.
- **Name:** Waiya (واعية), from 69:12, "an ear that retains" (10 December). Apps already use Mutqin, Muhkam, Thabbit,
  Tasmee', Lawh and Muraja'a. App id `com.silifton.waiya`; repository `zamansheikh/waiya`. A trademark search is still
  to do before publishing.
- **Icon:** the letter ع in gold on teal with sound arcs (`tools/make-icon.py`).
