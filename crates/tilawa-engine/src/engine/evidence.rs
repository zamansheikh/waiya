//! Upstream `src/engine/evidence.ts`: the engine's input, what the listener heard.
//!
//! Frame numbers (`start`, `end`, `startFrame`, `nFrames`, `decodedTo`, ...) are `i64`: they are whole numbers used to
//! index and subtract, and are only halved where upstream computes `(start + end) / 2`, which casts to `f64` there.
//! Token ids are `usize`. Float arrays (`ArrayLike<number>` upstream) are `Vec<f64>`; JSON `null` and absent both read
//! as `None`.

use serde::{Deserialize, Serialize};

use super::events::WordRef;

/// Auxiliary listener judgment over a complete seam, tied to one proposed spelling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeamInsertionEvidence {
    pub word: WordRef,
    pub observed: String,
    pub from_frame: i64,
    pub to_frame: i64,
    pub marginal: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecodedPhoneme {
    /// One token from the evidence inventory (one `char` for the shipped inventories).
    pub p: String,
    /// First and last frame (inclusive) of the token's CTC spike run.
    pub start: i64,
    pub end: i64,
    pub conf: f64,
    /// Retained by token-preserving evidence serialization and rechunking.
    #[serde(default, rename = "seamInsertions", skip_serializing_if = "Option::is_none")]
    pub seam_insertions: Option<Vec<SeamInsertionEvidence>>,
}

/// Per-frame top-k phoneme posteriors. See docs/evidence-contract.md.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopKPosteriors {
    pub k: usize,
    /// Absolute frame index of the first row.
    pub start_frame: i64,
    pub n_frames: i64,
    /// Row-major nFrames x k token ids; 0 is the CTC blank, 1..N index the inventory tokens.
    pub ids: Vec<usize>,
    /// Row-major nFrames x k probabilities, descending within a row.
    pub probs: Vec<f64>,
}

/// The 20 ms heads of [`MultiHeadPosteriors`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuxHeads {
    pub start_frame: i64,
    pub n_frames: i64,
    /// `timing_log_probs`: row-major nFrames x vocab natural-log probabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Vec<f64>>,
    /// P(geminated) per frame, from the 2-class `gem` head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gem: Option<Vec<f64>>,
    /// P(unit onset) per frame, from the `boundary` logit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<Vec<f64>>,
    /// P(reliable frame) per frame, from the `conf` logit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conf: Option<Vec<f64>>,
    /// `speech_state`: row-major nFrames x 3 probabilities, `[pSilence, pSpeech, pNonSpeech]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_state: Option<Vec<f64>>,
    /// Optional articulatory heads: row-major nFrames x 3 class probabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tafkheem: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ghunna: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qalqalah: Option<Vec<f64>>,
}

/// Tilawa-v2 multi-head outputs for the same 40 ms frames as `posteriors`. Every field is optional; a single-head v1
/// model attaches none of this. See docs/evidence-contract.md.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiHeadPosteriors {
    /// Absolute 40 ms frame of the first row.
    pub start_frame: i64,
    pub n_frames: i64,
    /// Classes per row: blank + inventory tokens.
    pub vocab: usize,
    /// Early-layer (`inter1_log_probs`) head: row-major nFrames x vocab natural-log probabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inter1: Option<Vec<f64>>,
    /// Local audio SNR estimate, in dB, per 40 ms frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr: Option<Vec<f64>>,
    /// The 20 ms heads. Aux frame `2f` and `2f + 1` fall inside 40 ms frame `f`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aux: Option<AuxHeads>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhonemeEvidence {
    /// Must equal the reference index inventory id.
    pub inventory: String,
    pub frame_ms: f64,
    pub phonemes: Vec<DecodedPhoneme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posteriors: Option<TopKPosteriors>,
    /// Tilawa-v2 multi-head outputs; absent on single-head models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heads: Option<MultiHeadPosteriors>,
    /// Frames before this one are final: no later evidence has a phoneme starting earlier. Optional; streams set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoded_to: Option<i64>,
}

/// Upstream `EvidenceError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceError(pub String);

impl std::fmt::Display for EvidenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EvidenceError {}
