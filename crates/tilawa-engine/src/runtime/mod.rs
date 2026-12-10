//! Upstream `src/runtime/`: from audio to evidence (resampler, fbank, listener on the model) and the session that runs
//! the engine on it. One module per upstream file, same names in snake_case (docs/PORTING.md).

pub mod audio;
pub mod capabilities;
pub mod fbank;
pub mod listener;
pub mod model;
pub mod session;
pub mod snr;
pub mod wav;
