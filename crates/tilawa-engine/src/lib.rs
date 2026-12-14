//! A Rust port of the Tilawa recitation engine, [`@tilawa/core`](https://github.com/yazinsai/tilawa) by yazinsai.
//!
//! It follows a reciter word by word and flags memorization mistakes, on the device. This crate is the engine only:
//! no FFI, no Flutter, no microphone. The app reaches it through the bridge crate in `rust/`.
//!
//! The port is a faithful translation of upstream's TypeScript (vendored in `upstream/tilawa-core-2.2.0/`), checked
//! against upstream's own output (`docs/PORTING.md`). [`js`] holds the JavaScript semantics the translation keeps.
//! [`lookback`] is this port's own: it reads the engine's events and changes none of them.

pub mod bench;
pub mod engine;
pub mod js;
pub mod lookback;
pub mod runtime;

/// This port's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The `@tilawa/core` release this port follows.
pub const UPSTREAM_SDK_VERSION: &str = "2.2.0";

/// The upstream engine commit that release ships (`packages/tilawa-core/scripts/pin.mjs`): the source of every ported
/// file, and of the parity output the port is checked against.
pub const UPSTREAM_ENGINE_COMMIT: &str = "c5010b95a60acb1099fa03207bbfaefb438f8ed6";
