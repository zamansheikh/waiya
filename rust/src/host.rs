//! The engine behind the API: loaded once, shared by every recitation (rust/src/api/recite.rs is the surface Dart
//! sees). Kept out of `api/` so flutter_rust_bridge doesn't try to expose it.

use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};

use anyhow::{anyhow, bail, Context, Result};
use tilawa_engine::engine::events::{CheckerEvent, EngineEvent};
use tilawa_engine::engine::reference::{load_reference_index, ReferenceAssetV3, ReferenceIndex};
use tilawa_engine::runtime::model::{BackendError, InferenceBackend, ModelManifest, Tensor};
use tilawa_ort::OrtBackend;

use crate::api::recite::PassageDto;

/// What one recitation needs from the engine; [`start_recitation`] builds it from the loaded engine.
pub(crate) trait Core: Send {
    /// Audio at `rate`; returns the events it produced.
    fn push(&mut self, samples: &[f32], rate: u32) -> Result<Vec<EngineEvent>>;
    /// Drains the audio and decides every open mistake.
    fn end(&mut self) -> Result<Vec<EngineEvent>>;
    /// Confirmed mistakes (upstream `session.mistakes()`).
    fn mistakes(&self) -> Vec<CheckerEvent>;
}

/// The model and reference, loaded once for every session.
pub(crate) struct Loaded {
    key: (String, String),
    pub(crate) manifest: ModelManifest,
    pub(crate) backend: Arc<Mutex<OrtBackend>>,
    /// Loaded once for the life of the app (8.5 MB of text and its indexes), so sessions borrow it for `'static`.
    pub(crate) index: &'static ReferenceIndex,
}

pub(crate) static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// One ONNX Runtime session shared by every recitation (they don't overlap; the lock makes sure).
pub(crate) struct SharedBackend(pub(crate) Arc<Mutex<OrtBackend>>);

impl InferenceBackend for SharedBackend {
    fn name(&self) -> &str {
        "onnxruntime"
    }

    fn run(&mut self, feeds: Vec<(String, Tensor)>) -> Result<std::collections::HashMap<String, Tensor>, BackendError> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).run(feeds)
    }
}

/// Loads the model and the reference for every later session (once; later calls with the same paths do nothing).
pub(crate) fn load(model_dir: String, reference_path: String, threads: u32) -> Result<()> {
    let key = (model_dir.clone(), reference_path.clone());
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if loaded.as_ref().is_some_and(|l| l.key == key) {
        return Ok(());
    }
    let dir = Path::new(&model_dir);
    let manifest = ModelManifest::from_json(&std::fs::read_to_string(dir.join("manifest.json")).context("reading the model manifest")?)?;
    let backend = OrtBackend::from_file(&dir.join(&manifest.file), threads.max(1) as usize).map_err(|e| anyhow!(e))?;
    let json = std::fs::read_to_string(&reference_path).context("reading the reference")?;
    let asset: ReferenceAssetV3 = serde_json::from_str(&json).context("parsing the reference")?;
    let index = load_reference_index(&asset).map_err(|e| anyhow!("{e:?}"))?;
    if manifest.inventory != index.inventory_id {
        bail!("Model inventory {} does not match reference {}", manifest.inventory, index.inventory_id);
    }
    *loaded = Some(Loaded { key, manifest, backend: Arc::new(Mutex::new(backend)), index: Box::leak(Box::new(index)) });
    Ok(())
}


/// Builds a recitation's [`Core`] from the loaded engine: the session port (crates/tilawa-engine runtime/session.rs),
/// once the tracker and checker ports land.
pub(crate) fn make_core(passage: Option<PassageDto>) -> Result<Box<dyn Core>> {
    let _ = passage;
    bail!("the engine port is not finished yet: the tracker and checker are still being ported")
}

/// Events waiting for Dart to attach, then passed straight on; dropping the sink closes Dart's stream.
#[derive(Default)]
pub(crate) struct Outbox {
    sink: Option<crate::frb_generated::StreamSink<crate::api::recite::EngineEventDto>>,
    pending: Vec<crate::api::recite::EngineEventDto>,
    closed: bool,
}

impl Outbox {
    pub(crate) fn send(&mut self, events: Vec<crate::api::recite::EngineEventDto>) {
        match &self.sink {
            Some(sink) => events.into_iter().for_each(|e| {
                let _ = sink.add(e);
            }),
            None => self.pending.extend(events),
        }
    }

    pub(crate) fn attach(&mut self, sink: crate::frb_generated::StreamSink<crate::api::recite::EngineEventDto>) {
        for e in self.pending.drain(..) {
            let _ = sink.add(e);
        }
        if !self.closed {
            self.sink = Some(sink);
        }
    }

    pub(crate) fn close(&mut self) {
        self.closed = true;
        self.sink = None;
    }
}

pub(crate) enum Cmd {
    Audio(Vec<f32>, u32),
    Finish(mpsc::Sender<Result<Vec<crate::api::recite::EngineEventDto>, String>>),
}

