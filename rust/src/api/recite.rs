//! Live recitation sessions: microphone audio in, the engine's events out (to `lib/engine/rust_engine.dart`, which maps
//! them onto `lib/engine/recitation.dart`). The model and reference are loaded once with [`load_engine`]; each
//! [`Recitation`] runs on its own thread, so audio pushes never wait for inference.

use anyhow::{bail, Result};
use flutter_rust_bridge::frb;

use crate::frb_generated::StreamSink;

/// A word: surah, ayah and word, all from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordDto {
    pub surah: u16,
    pub ayah: u16,
    pub word: u16,
}

/// A memorization passage.
#[derive(Debug, Clone, Copy)]
pub struct PassageDto {
    pub surah: u16,
    pub from_ayah: u16,
    pub to_ayah: u16,
}

/// One engine event, flattened for Dart. `kind` is `position` or `checker` (upstream's event type); each kind sets
/// its own fields and leaves the others empty.
#[derive(Debug, Clone)]
pub struct EngineEventDto {
    pub kind: String,
    /// Session audio clock, ms.
    pub time_ms: f64,
    /// position: `acquiring`, `locked`, `ambiguous` or `lost`.
    pub tracker_state: Option<String>,
    /// position: the word just recited (`observed[0].word`), and where its run started (`observed[0].span.start`).
    pub word: Option<WordDto>,
    pub span_start: Option<WordDto>,
    /// position, memorization: the word the reciter should be on.
    pub expected: Option<WordDto>,
    /// position: `observed[0].confidence`; checker: the decision's confidence.
    pub confidence: f64,
    /// position: words to show as not recited again.
    pub withdrawn: Vec<WordDto>,
    /// checker: the mistake's id, state (`suspected`, `confirmed`, `resolved`, `uncertain`) and class
    /// (`wrong_word`, `omitted_word`, `added_word`, `skipped_passage`).
    pub id: Option<String>,
    pub checker_state: Option<String>,
    pub error_class: Option<String>,
    pub location: Option<WordDto>,
    pub expected_phonemes: Option<String>,
    pub observed_phonemes: Option<String>,
    /// checker: a suspected omission the reciter has read past.
    pub due: bool,
}

/// Loads the model and the reference for every later session (once; later calls with the same paths do nothing).
pub fn load_engine(model_dir: String, reference_path: String, threads: u32) -> Result<()> {
    let _ = (model_dir, reference_path, threads);
    bail!("the engine port is not finished yet")
}

/// One recitation, running on its own thread.
#[frb(opaque)]
pub struct Recitation {
    _private: (),
}

/// Starts a session: memorization of `passage`, or free recitation without one. Attach [`Recitation::events`] before
/// pushing audio (events before that are kept for it).
pub fn start_recitation(passage: Option<PassageDto>) -> Result<Recitation> {
    let _ = passage;
    bail!("the engine port is not finished yet")
}

impl Recitation {
    /// The session's events, in order, until it finishes.
    pub fn events(&self, sink: StreamSink<EngineEventDto>) -> Result<()> {
        let _ = sink;
        Ok(())
    }

    /// Little-endian 16-bit mono PCM at `sample_rate`. Returns at once; the session's thread runs the model.
    #[frb(sync)]
    pub fn push_pcm16(&self, bytes: Vec<u8>, sample_rate: u32) -> Result<()> {
        let _ = (bytes, sample_rate);
        Ok(())
    }

    /// Ends the session: drains the audio, decides every open mistake, closes the event stream, and returns the
    /// mistakes (upstream `session.mistakes()`).
    pub fn finish(&self) -> Result<Vec<EngineEventDto>> {
        Ok(Vec::new())
    }
}
