//! The engine behind the API: loaded once, shared by every recitation (rust/src/api/recite.rs is the surface Dart
//! sees). Kept out of `api/` so flutter_rust_bridge doesn't try to expose it.

use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use tilawa_engine::engine::events::{CheckerEvent, EngineEvent};
use tilawa_engine::engine::reference::{load_reference_index, PhraseAsset, ReferenceAssetV3};
use tilawa_engine::runtime::model::ModelManifest;
use tilawa_engine::runtime::session::{create_engine, Engine, EngineOptions, MemorizationPassage, Session, SessionPolicy};
use tilawa_ort::{OrtBackend, SharedOrt};

use crate::api::recite::PassageDto;

/// What one recitation needs from the engine; [`make_core`] builds it from the loaded engine.
pub(crate) trait Core: Send {
    /// Audio at `rate`; returns the events it produced.
    fn push(&mut self, samples: &[f32], rate: u32) -> Result<Vec<EngineEvent>>;
    /// Drains the audio and decides every open mistake.
    fn end(&mut self) -> Result<Vec<EngineEvent>>;
    /// Confirmed mistakes (upstream `session.mistakes()`).
    fn mistakes(&self) -> Vec<CheckerEvent>;
}

/// The engine (model + reference), loaded once for every session.
pub(crate) struct Loaded {
    key: (String, String),
    engine: Engine,
}

pub(crate) static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

/// Loads the model and the reference for every later session (once; later calls with the same paths do nothing).
pub(crate) fn load(model_dir: String, reference_path: String, threads: u32) -> Result<()> {
    let key = (model_dir.clone(), reference_path.clone());
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    if loaded.as_ref().is_some_and(|l| l.key == key) {
        return Ok(());
    }
    let dir = Path::new(&model_dir);
    let manifest = ModelManifest::from_json(&std::fs::read_to_string(dir.join("manifest.json")).context("reading the model manifest")?)?;
    let backend = SharedOrt::new(OrtBackend::from_file(&dir.join(&manifest.file), threads.max(1) as usize).map_err(|e| anyhow!(e))?);
    let json = std::fs::read_to_string(&reference_path).context("reading the reference")?;
    let asset: ReferenceAssetV3 = serde_json::from_str(&json).context("parsing the reference")?;
    let index = load_reference_index(&asset).map_err(|e| anyhow!("{e:?}"))?;
    let engine = create_engine(EngineOptions {
        reference: Arc::new(index),
        phrases: Some(PhraseAsset::bundled()),
        manifest,
        backend: Box::new(move || Box::new(backend.clone())),
        record_evidence: false,
    })?;
    *loaded = Some(Loaded { key, engine });
    Ok(())
}

/// A recitation's session on the loaded engine.
struct SessionCore(Session);

impl SessionCore {
    /// Each run from the first word the reciter was heard saying, not from where the tracker caught up with them.
    fn from_the_first_word(&mut self, mut events: Vec<EngineEvent>) -> Vec<EngineEvent> {
        for e in &mut events {
            let EngineEvent::Position(p) = e else { continue };
            let Some(from) = self.0.heard_from(p) else { continue };
            p.observed[0].span.start = from;
        }
        events
    }
}

impl Core for SessionCore {
    fn push(&mut self, samples: &[f32], rate: u32) -> Result<Vec<EngineEvent>> {
        let events = self.0.push_audio(samples, rate)?;
        Ok(self.from_the_first_word(events))
    }

    fn end(&mut self) -> Result<Vec<EngineEvent>> {
        let events = self.0.end()?;
        Ok(self.from_the_first_word(events))
    }

    fn mistakes(&self) -> Vec<CheckerEvent> {
        self.0.mistakes()
    }
}

/// Starts a session on the loaded engine: memorization of `passage`, or free recitation.
pub(crate) fn make_core(passage: Option<PassageDto>) -> Result<Box<dyn Core>> {
    let loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let engine = &loaded.as_ref().ok_or_else(|| anyhow!("the engine is not loaded: call load_engine first"))?.engine;
    let session = match passage {
        Some(p) => engine.start_memorization(
            MemorizationPassage { surah: p.surah.into(), from_ayah: p.from_ayah.into(), to_ayah: p.to_ayah.into() },
            SessionPolicy::default(),
        )?,
        None => engine.start_free_recitation(SessionPolicy::default()),
    };
    Ok(Box::new(SessionCore(session)))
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

