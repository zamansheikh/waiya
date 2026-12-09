# Project notes for coding agents

A Flutter app for Android and iOS on a Rust port of the Tilawa recitation engine (`@tilawa/core` 2.2.0,
github.com/yazinsai/tilawa). Read `README.md` and `docs/PLAN.md` first; this file is what they don't say.

## How it is put together

- `crates/tilawa-engine/` is the port. It knows nothing about Flutter, FFI or the microphone, so it can be tested with
  plain `cargo test` and driven by a CLI.
- `rust/` (`rust_lib_tilawa`) is the bridge crate. `rust/src/api/` is the whole surface the app sees; keep it thin.
- `lib/src/rust/`, `rust/src/frb_generated.rs` and `rust_builder/` are generated. Never edit them; run
  `flutter_rust_bridge_codegen generate` after changing `rust/src/api`.
- The upstream fork is `zamansheikh/tilawa` (identical to `yazinsai/tilawa` on 9 December 2026). Port from
  `packages/tilawa-core/src` at the commit in `UPSTREAM_ENGINE_COMMIT` (`crates/tilawa-engine/src/lib.rs`).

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
