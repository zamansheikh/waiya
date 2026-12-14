//! Upstream `src/runtime/session.ts`: the engine that runs the listener, tracker and checker on a session's audio,
//! and the evidence grid that cuts the listener's output into cells for them.

use std::sync::Arc;

use crate::engine::checker::{create_checker, Checker, CheckerOptions, CheckerPolicy, DeclaredPassage};
use crate::engine::events::{CapabilityEvent, CheckerEvent, EngineEvent, PositionEvent, WordRef, EVENT_SCHEMA_VERSION};
use crate::engine::evidence::{DecodedPhoneme, PhonemeEvidence, TopKPosteriors};
use crate::engine::multihead::HeadsBuffer;
use crate::engine::reference::{PhraseAsset, ReferenceIndex};
use crate::engine::tracker::{create_tracker, tracker_input, Tracker, TrackerMode, TrackerOptions, TrackerPassage, TRACKER_ACQUIRE_MS};
use crate::js;
use crate::lookback::LookBack;
use crate::runtime::capabilities::capabilities;
use crate::runtime::listener::{Listener, ListenerOptions};
use crate::runtime::model::{BackendError, InferenceBackend, ModelManifest};

struct Post {
    k: usize,
    start_frame: i64,
    ids: Vec<usize>,
    probs: Vec<f64>,
}

/// Upstream `evidenceGrid`: cuts an evidence stream into cells of `ms` audio by phoneme start, whatever chunks it
/// arrives in. A cell is ready once a phoneme from a later cell arrives or decoding has passed its end.
pub struct EvidenceGrid {
    ms: f64,
    held: Vec<DecodedPhoneme>,
    frame_ms: f64,
    inventory: String,
    post: Option<Post>,
    heads: HeadsBuffer,
}

impl EvidenceGrid {
    pub fn new(ms: f64) -> Self {
        Self { ms, held: Vec::new(), frame_ms: 0.0, inventory: String::new(), post: None, heads: HeadsBuffer::new() }
    }

    fn cell_of(&self, frame: i64) -> f64 {
        ((frame as f64 * self.frame_ms) / self.ms).floor()
    }

    fn cut(&mut self, n: usize, until: f64, decoded_to: Option<i64>) -> PhonemeEvidence {
        let mut e = PhonemeEvidence {
            inventory: self.inventory.clone(),
            frame_ms: self.frame_ms,
            phonemes: self.held.drain(..n).collect(),
            posteriors: None,
            heads: None,
            decoded_to,
        };
        if let Some(post) = self.post.as_mut() {
            let stored = post.start_frame as f64 + post.ids.len() as f64 / post.k as f64;
            let take = js::max(0.0, js::min(until, stored) - post.start_frame as f64) as i64;
            let count = (take as usize * post.k).min(post.ids.len());
            e.posteriors = Some(TopKPosteriors {
                k: post.k,
                start_frame: post.start_frame,
                n_frames: take,
                ids: post.ids.drain(..count).collect(),
                probs: post.probs.drain(..count).collect(),
            });
            post.start_frame += take;
            if self.heads.length() > 0 {
                e.heads = self.heads.take(take);
            }
        }
        e
    }

    pub fn add(&mut self, e: &PhonemeEvidence) {
        self.frame_ms = e.frame_ms;
        self.inventory.clone_from(&e.inventory);
        self.held.extend(e.phonemes.iter().cloned());
        if let Some(p) = &e.posteriors {
            let post = self.post.get_or_insert_with(|| Post { k: p.k, start_frame: p.start_frame, ids: Vec::new(), probs: Vec::new() });
            post.ids.extend_from_slice(&p.ids);
            post.probs.extend_from_slice(&p.probs);
        }
        if let Some(h) = &e.heads {
            self.heads.add(h);
        }
    }

    /// Complete cells; `decoded`: the first frame whose phonemes may still be coming, when the source knows it.
    pub fn ready(&mut self, decoded: Option<i64>) -> Vec<PhonemeEvidence> {
        let mut out = Vec::new();
        while !self.held.is_empty() {
            let c = self.cell_of(self.held[0].start);
            let n = self.held.iter().position(|p| self.cell_of(p.start) > c);
            if n.is_none() && !decoded.is_some_and(|d| self.cell_of(d) > c) {
                break;
            }
            let end = (((c + 1.0) * self.ms) / self.frame_ms).ceil() as i64;
            let (count, until) = match n {
                None => (self.held.len(), end as f64),
                Some(n) => (n, self.held[n].start as f64),
            };
            out.push(self.cut(count, until, Some(end)));
        }
        out
    }

    pub fn rest(&mut self) -> Vec<PhonemeEvidence> {
        let mut out = self.ready(None);
        if !self.held.is_empty() || self.post.as_ref().is_some_and(|p| !p.ids.is_empty()) {
            out.push(self.cut(self.held.len(), f64::INFINITY, None));
        }
        out
    }
}

// ---- The engine: upstream `createEngine` and its sessions (memorization passages, free recitation). ----

/// Upstream `MemorizationPassage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemorizationPassage {
    pub surah: u32,
    pub from_ayah: u32,
    pub to_ayah: u32,
}

/// Upstream `SessionPolicy`, as the research session receives it (the public session's defaults live in the checker).
#[derive(Debug, Clone, Default)]
pub struct SessionPolicy {
    /// A self-correction (or a recovered skip) goes `suspected` then `resolved`; count it as a mistake? Default false.
    pub count_self_corrections: Option<bool>,
    /// The tracker and checker see evidence in cells of this much audio on a fixed grid. Default: one CTC frame.
    pub evidence_ms: Option<f64>,
}

/// Upstream `EngineOptions`.
pub struct EngineOptions {
    pub reference: Arc<ReferenceIndex>,
    pub phrases: Option<PhraseAsset>,
    pub manifest: ModelManifest,
    /// Makes the inference backend for a session's listener (sessions don't overlap, so one shared runtime will do).
    pub backend: Box<dyn Fn() -> Box<dyn InferenceBackend + Send> + Send + Sync>,
    /// Keep every evidence cell for `Session::evidence` (parity runs, bug reports).
    pub record_evidence: bool,
}

/// Upstream `Engine`.
pub struct Engine {
    options: EngineOptions,
    caps: CapabilityEvent,
}

/// The session's mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    Memorization,
    Free,
}

#[derive(Debug)]
pub enum EngineError {
    /// The model's inventory doesn't match the reference's.
    Inventory(String),
    /// No such passage in the reference.
    Passage(String),
    Backend(BackendError),
    Evidence(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inventory(s) | Self::Passage(s) | Self::Evidence(s) => f.write_str(s),
            Self::Backend(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EngineError {}

pub fn create_engine(options: EngineOptions) -> Result<Engine, EngineError> {
    let index = &options.reference;
    if options.manifest.inventory != index.inventory_id {
        return Err(EngineError::Inventory(format!(
            "Model inventory {} does not match reference {}",
            options.manifest.inventory, index.inventory_id
        )));
    }
    let (supported, unsupported) = capabilities(&options.manifest.supported);
    let caps = CapabilityEvent {
        v: EVENT_SCHEMA_VERSION,
        model_version: options.manifest.id.clone(),
        reference_version: index.version.clone(),
        supported,
        unsupported,
    };
    Ok(Engine { options, caps })
}

impl Engine {
    pub fn capabilities(&self) -> &CapabilityEvent {
        &self.caps
    }

    /// The passage's first and last words: the first word of `from_ayah` and the last of `to_ayah` that have phonemes.
    pub fn declare(&self, p: MemorizationPassage) -> Result<(WordRef, WordRef), EngineError> {
        let index = &self.options.reference;
        let words = |ayah: u32| index.words.iter().filter(move |w| w.surah == p.surah && w.ayah == ayah && w.end > w.start);
        let first = words(p.from_ayah).next();
        let last = words(p.to_ayah).last();
        match (first, last) {
            (Some(f), Some(l)) if p.to_ayah >= p.from_ayah => Ok((f.word_ref(), l.word_ref())),
            _ => Err(EngineError::Passage(format!("No passage {}:{}-{}", p.surah, p.from_ayah, p.to_ayah))),
        }
    }

    pub fn start_memorization(&self, passage: MemorizationPassage, policy: SessionPolicy) -> Result<Session, EngineError> {
        let declared = self.declare(passage)?;
        Ok(self.start(SessionMode::Memorization, Some(declared), policy))
    }

    pub fn start_free_recitation(&self, policy: SessionPolicy) -> Session {
        self.start(SessionMode::Free, None, policy)
    }

    fn start(&self, mode: SessionMode, passage: Option<(WordRef, WordRef)>, policy: SessionPolicy) -> Session {
        let o = &self.options;
        let tracker = create_tracker(
            o.reference.clone(),
            TrackerOptions {
                mode: Some(if passage.is_some() { TrackerMode::Memorization } else { TrackerMode::Free }),
                phrases: o.phrases.clone(),
                acquire_ms: Some(TRACKER_ACQUIRE_MS),
                passage: passage.map(|(from, to)| TrackerPassage { from, to }),
                ..Default::default()
            },
        );
        let checker = create_checker(
            o.reference.clone(),
            CheckerOptions {
                phrases: o.phrases.clone(),
                policy: Some(CheckerPolicy {
                    count_resolved: Some(policy.count_self_corrections.unwrap_or(false)),
                    ..Default::default()
                }),
                passage: passage.map(|(from, to)| DeclaredPassage { from, to }),
                ..Default::default()
            },
        );
        let listener = Listener::new((o.backend)(), o.manifest.clone(), ListenerOptions { posteriors: true, ..Default::default() });
        let frame_ms = f64::from(o.manifest.frame_ms);
        Session {
            mode,
            passage,
            capabilities: self.caps.clone(),
            tracker,
            checker,
            listener,
            cells: EvidenceGrid::new(policy.evidence_ms.unwrap_or(frame_ms)),
            record: o.record_evidence,
            recorded: Vec::new(),
            lookback: LookBack::new(o.reference.clone()),
        }
    }
}

/// Upstream `Session` (the research session; the public wrapper adds only lifecycle, which the app's thread owns).
pub struct Session {
    pub mode: SessionMode,
    /// The declared passage's first and last words; None in free recitation.
    pub passage: Option<(WordRef, WordRef)>,
    pub capabilities: CapabilityEvent,
    tracker: Tracker,
    checker: Checker,
    listener: Listener,
    cells: EvidenceGrid,
    record: bool,
    recorded: Vec<PhonemeEvidence>,
    /// Not upstream's: what was heard lately, to find the words said before the tracker found the place.
    lookback: LookBack,
}

impl Session {
    fn step(&mut self, e: PhonemeEvidence) -> Result<Vec<EngineEvent>, EngineError> {
        self.lookback.hear(&e);
        // Posteriors feed the checker's local-window check only; the tracker runs on the decode.
        let out = self.tracker.push(&tracker_input(&e)).map_err(|e| EngineError::Evidence(format!("{e:?}")))?;
        let checked = self.checker.push(&e, &out);
        if self.record {
            self.recorded.push(e);
        }
        Ok(out.into_iter().chain(checked).collect())
    }

    fn feed(&mut self, ready: Vec<PhonemeEvidence>) -> Result<Vec<EngineEvent>, EngineError> {
        let mut events = Vec::new();
        for e in ready {
            events.extend(self.step(e)?);
        }
        Ok(events)
    }

    fn finish(&mut self) -> Vec<EngineEvent> {
        let out = self.tracker.end();
        let checked = self.checker.end(&out);
        out.into_iter().chain(checked).collect()
    }

    /// Microphone or file audio at any sample rate.
    pub fn push_audio(&mut self, samples: &[f32], sample_rate: u32) -> Result<Vec<EngineEvent>, EngineError> {
        if let Some(e) = self.listener.push(samples, sample_rate).map_err(EngineError::Backend)? {
            self.cells.add(&e);
        }
        let ready = self.cells.ready(Some(self.listener.decoded()));
        self.feed(ready)
    }

    /// Drains the listener and decides every open error. (The v3 reference has word boundaries and v3 has no
    /// insertion teacher, so upstream's end-of-session re-decoding never runs; it isn't ported.)
    pub fn end(&mut self) -> Result<Vec<EngineEvent>, EngineError> {
        if let Some(e) = self.listener.end().map_err(EngineError::Backend)? {
            self.cells.add(&e);
        }
        let rest = self.cells.rest();
        let mut events = self.feed(rest)?;
        events.extend(self.finish());
        Ok(events)
    }

    /// Evidence from another listener, bypassing the model; use `end_evidence` to finish.
    pub fn push_evidence(&mut self, e: &PhonemeEvidence) -> Result<Vec<EngineEvent>, EngineError> {
        self.cells.add(e);
        let decoded = e.posteriors.as_ref().map(|p| p.start_frame + p.n_frames);
        let ready = self.cells.ready(decoded);
        self.feed(ready)
    }

    pub fn end_evidence(&mut self) -> Result<Vec<EngineEvent>, EngineError> {
        let rest = self.cells.rest();
        let mut events = self.feed(rest)?;
        events.extend(self.finish());
        Ok(events)
    }

    /// Not upstream's: the first word the reciter is heard saying in the run `event` is in, which may be before the run's
    /// own start (`observed[0].span.start`). Call it once for each position event, in order ([`LookBack::run_start`]).
    pub fn heard_from(&mut self, event: &PositionEvent) -> Option<WordRef> {
        self.lookback.run_start(event)
    }

    /// Confirmed errors, plus resolved ones when the policy counts self-corrections.
    pub fn mistakes(&self) -> Vec<CheckerEvent> {
        self.checker.mistakes()
    }

    /// The evidence so far, when the engine records it; otherwise empty.
    pub fn evidence(&self) -> &[PhonemeEvidence] {
        &self.recorded
    }
}
