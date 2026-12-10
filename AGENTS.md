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
  mirror). No analytics, accounts or ads.
- **Never commit recordings** of anyone's recitation, ours included. Parity clips live outside the repo.
- **Keep upstream's credit.** `NOTICE.md` carries upstream's MIT notice; the app needs a credits page for the models'
  training data before any release.
