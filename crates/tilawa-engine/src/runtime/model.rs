//! A model as the engine sees it: upstream `src/runtime/model.ts`. The manifest that sits next to each exported
//! model, the tensors that go in and out of it, and the backend that runs it. The engine never names a runtime; the
//! ONNX Runtime backend lives in `crates/tilawa-ort`.

use std::collections::HashMap;

use serde::Deserialize;

/// Upstream `StateSpec`: one streaming state tensor the model takes in and gives back as `new_<name>`.
#[derive(Debug, Clone, Deserialize)]
pub struct StateSpec {
    pub name: String,
    pub shape: Vec<i64>,
    pub dtype: DType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DType {
    Float32,
    Int64,
}

/// Upstream `HeadSpec`: one output head of a Tilawa-v2 multi-head graph.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadSpec {
    pub name: String,
    pub shape: Vec<i64>,
    /// 40 for the CTC heads, 20 for the aux heads.
    pub frame_ms: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FbankSpec {
    pub mels: usize,
    pub pad_value: f32,
}

/// Upstream `ModelManifest`: `manifest.json` next to each exported model. Fields the port doesn't read yet are left
/// out; serde ignores them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelManifest {
    pub schema: u32,
    pub id: String,
    pub arch: String,
    /// Must equal the reference index inventory id.
    pub inventory: String,
    /// Token `i + 1` is the `i`th character (all of them are single UTF-16 units, so upstream's string index and a
    /// `char` index agree); 0 is the CTC blank.
    pub tokens: String,
    pub sample_rate: u32,
    pub frame_ms: u32,
    pub fbank: FbankSpec,
    /// Fbank frames per call, and frames to advance by.
    pub window: usize,
    pub shift: usize,
    pub states: Vec<StateSpec>,
    pub word_boundary: Option<u32>,
    pub aux_frame_ms: Option<u32>,
    pub heads: Option<HashMap<String, HeadSpec>>,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    /// Error classes the model's evidence supports (upstream `LoadedModel.supported`, from the registry tier); the rest
    /// are reported `unsupported`.
    #[serde(default)]
    pub supported: Vec<crate::engine::events::ErrorClass>,
}

impl ModelManifest {
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    /// Audio one call advances by, in milliseconds: `shift` fbank frames of 10 ms.
    pub fn shift_ms(&self) -> f64 {
        self.shift as f64 * 10.0
    }
}

/// Upstream `Tensor`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub data: TensorData,
    pub dims: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TensorData {
    F32(Vec<f32>),
    I64(Vec<i64>),
}

impl Tensor {
    pub fn zeros(dtype: DType, dims: &[i64]) -> Self {
        let n = dims.iter().product::<i64>() as usize;
        let data = match dtype {
            DType::Float32 => TensorData::F32(vec![0.0; n]),
            DType::Int64 => TensorData::I64(vec![0; n]),
        };
        Self { data, dims: dims.to_vec() }
    }

    pub fn f32(&self) -> Option<&[f32]> {
        match &self.data {
            TensorData::F32(v) => Some(v),
            TensorData::I64(_) => None,
        }
    }

    pub fn i64(&self) -> Option<&[i64]> {
        match &self.data {
            TensorData::I64(v) => Some(v),
            TensorData::F32(_) => None,
        }
    }
}

pub type BackendError = Box<dyn std::error::Error + Send + Sync>;

/// Upstream `InferenceBackend`: one session of the model, whatever the runtime.
pub trait InferenceBackend {
    fn name(&self) -> &str;
    fn run(&mut self, feeds: Vec<(String, Tensor)>) -> Result<HashMap<String, Tensor>, BackendError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_v2_manifest() {
        let m = ModelManifest::from_json(
            r#"{"schema":2,"id":"m","arch":"zipformer2-streaming-v2-multihead","inventory":"tilawa-atomic-v3",
            "tokens":"|ءب","sampleRate":16000,"frameMs":40,"fbank":{"mels":80,"padValue":-23.0259},"window":45,
            "shift":32,"states":[{"name":"processed_lens","shape":[1],"dtype":"int64"}],"wordBoundary":1,
            "auxFrameMs":20,"file":"model.onnx","bytes":1,"sha256":"x","trainStep":4303}"#,
        )
        .unwrap();
        assert_eq!(m.tokens.chars().nth(1), Some('ء'));
        assert_eq!(m.states[0].dtype, DType::Int64);
        assert_eq!(m.shift_ms(), 320.0);
    }
}
