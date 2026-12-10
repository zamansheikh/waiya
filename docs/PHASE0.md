# Phase 0 results

(Run while the app was still called tilawa-mobile; it is Waiya now. Paths below are current.)

Done 9–10 December 2026. The question was whether the Tilawa model runs from Rust inside the Flutter app on both
platforms, fast enough, before porting the engine (`docs/PLAN.md`).

**Answer: yes.** The `lite` model runs through ONNX Runtime from Rust on the Mac, in the app on Android and in the app
on iOS, at under 3% of real time everywhere it was measured. The app downloads the model on first launch, and
microphone audio reaches Rust at the rate it's recorded.

## Numbers

One call takes 45 fbank frames plus the model's 74 streaming state tensors (2.5 MB) and gives back 8 output frames:
it covers 320 ms of audio. Each run streams 60 calls of deterministic input from zero states, carrying the states from
call to call as upstream's listener does (`tilawa_engine::bench`).

| Where | Threads | Load | Median per call | p95 | Share of real time |
|---|---|---|---|---|---|
| Mac (Apple M5), `tilawa bench` | 1 | 203 ms | 4.9 ms | 5.1 ms | 1.5% |
| Mac | 2 | 173 ms | 4.2 ms | 4.4 ms | 1.3% |
| Mac | 4 | 183 ms | 3.9 ms | 4.4 ms | 1.2% |
| Android 37.1 emulator (arm64, 16 KB pages), in the app | 1 | 298 ms | 8.1 ms | 10.9 ms | 2.5% |
| Android emulator | 2 | 293 ms | 9.0 ms | 11.6 ms | 2.8% |
| iPhone 17 Pro simulator (iOS 26.5), in the app | 1 | 220 ms | 5.4 ms | 5.5 ms | 1.7% |
| iPhone simulator | 2 | 156 ms | 4.7 ms | 5.6 ms | 1.5% |

The emulator and simulator run on the Mac's own cores, so they say little about a phone. A 2020 mid-range phone (the
target floor) is likely several times slower; even ten times slower is a quarter of real time. **Real phones are still
to measure** (`flutter test integration_test/model_test.dart -d <phone>` prints the same line).

More threads barely help on one call this small, and they change results in the last digits (see below), so the
engine runs on one thread.

## Does the Rust side compute the same thing as upstream?

- **Mac, Rust vs onnxruntime-node 1.30.0 (what upstream's Node build uses), same input, one thread:** the first three
  calls' log-probs are bit-identical, and so is the checksum of every output after 60 chained calls (19935.0355).
  `parity/infer.mjs` and `parity/compare.mjs` reproduce this.
- **Across machines** the last digits differ: after 60 calls the checksum is 19935.04 on the Mac, 19937.96 on the
  Android emulator and 19940.23 on the iPhone simulator, from ONNX Runtime picking different math kernels per CPU.
  Upstream's own parity test allows for this (evidence floats within 2e-4, made on macOS, run on Linux). So the exact
  parity check runs on the desktop, against upstream on the same machine.
- **Thread count** also moves the last digits (19935.04 on one thread, 19945.37 on two, on the same Mac).

## tract: rejected

tract 0.23.11 (pure Rust, no native library) loads the int8 model and runs it, after two fixes in the trial
(`spikes/tract-trial`: outputs keyed by ONNX label, an integer state cast back to int64). But:

- its log-probs differ from ONNX Runtime's by up to 0.15, against the 2e-4 parity allows. The top phoneme agreed on
  all 24 frames compared, but the checker works on the probabilities, so it would flag different mistakes from
  upstream;
- it loads in 2.8 s (ONNX Runtime: 0.2 s) and runs a call in 6.1 ms (4.9 ms).

## ONNX Runtime per platform

| Platform | Where ONNX Runtime 1.30.0 comes from | How Rust reaches it |
|---|---|---|
| Mac (CLI, tests) | Microsoft's GitHub release, `tools/fetch-ort.sh` (sha256 from GitHub's digest) | `ort` with `load-dynamic`, `.ort/libonnxruntime.1.30.0.dylib` |
| Android | Maven: `com.microsoft.onnxruntime:onnxruntime-android:1.30.0` (`android/app/build.gradle.kts`) | `ort` with `load-dynamic`, `libonnxruntime.so` by name |
| iOS | Microsoft's NuGet package `Microsoft.ML.OnnxRuntime` 1.30.0, `tools/fetch-ort-ios.sh` (SHA-512 from NuGet's catalog) | `ort` linked statically (`ORT_IOS_XCFWK_PATH`), vendored by `rust_builder/ios/rust_lib_waiya.podspec` |

iOS took four fixes, all in the repo now:

1. **Where to get it.** The usual source, the `onnxruntime-c` CocoaPod, downloads from download.onnxruntime.ai, which
   still doesn't answer (upstream saw it failing on 30 November). Building from source was tried and dropped: GitHub's
   archive downloads ran at about 26 KB/s and broke off, and the build fetches about 20 more archives the same way.
   Microsoft's NuGet package carries the same static `onnxruntime.xcframework` (device arm64, simulator arm64/x86_64)
   and downloads at 5 MB/s.
2. **UIKit and Network.** That build also calls `UIDevice` and `nw_path_*`, which `ort` doesn't link:
   `crates/tilawa-ort/build.rs` adds both frameworks for iOS.
3. **No Intel simulator.** `ort` has no linking path for `x86_64-apple-ios`; the podspec excludes that slice for the
   plugin and the app. Simulators here are Apple silicon.
4. **iOS 15.1.** ONNX Runtime needs it; the app's minimum went from 15.0 to 15.1.

## Model download

The app downloads `manifest.json` and `model.onnx` (24.9 MB) from `https://tilawa.dev/v3/models/<id>/1/` into its
support folder on first launch, streamed to a `.part` file and kept only if the sha256 matches upstream's v3 registry
(`rust/src/api/models.rs`). Done in the app on both the Android emulator and the iPhone simulator.

## Microphone

The `record` package streams 16 kHz mono 16-bit PCM; Dart pushes each chunk into Rust (`rust/src/api/audio.rs`). On the
Android emulator: 324 chunks, 20.7 s of audio in 20.7 s. The emulator has no microphone (it was started without
audio), so the level read silence; real speech is still to check on a phone. On iOS it builds; it hasn't been run,
since the simulator would ask for the Mac's microphone.

## Not done yet

- Real phones: the timings above, and the microphone with real speech.
- A release build on an iPhone. A debug build launched by hand on the simulator showed a blank screen (the app was
  running, nothing drew); started through `flutter run` it works. Not investigated.
- `ureq` pulls in `aws-lc-rs` for TLS, which compiles a C library per target. It builds for Android and iOS; switching
  to `ring` would make builds lighter.
