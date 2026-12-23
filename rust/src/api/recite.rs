//! Live recitation sessions: microphone audio in, the engine's events out (to `lib/engine/rust_engine.dart`, which maps
//! them onto `lib/engine/recitation.dart`). The model and reference are loaded once with [`load_engine`]; each
//! [`Recitation`] runs on its own thread, so audio pushes never wait for inference.

use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use anyhow::{anyhow, bail, Result};
use flutter_rust_bridge::frb;
use serde::Serialize;
use tilawa_engine::engine::events::{EngineEvent, WordRef};

use crate::api::audio::pcm16le_to_f32;
use crate::frb_generated::StreamSink;

/// A word: surah, ayah and word, all from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordDto {
    pub surah: u16,
    pub ayah: u16,
    pub word: u16,
}

/// A place that fits what was heard: the run's first word and its last.
#[derive(Debug, Clone, Copy)]
pub struct PlaceDto {
    pub start: WordDto,
    pub word: WordDto,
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
    /// position: the word just recited (`observed[0].word`), and where its run started (`observed[0].span.start`, or an
    /// earlier word the reciter was heard saying before the engine found the place).
    pub word: Option<WordDto>,
    pub span_start: Option<WordDto>,
    /// position: every place that still fits, best first, while there are several (`ambiguous`); else empty.
    pub places: Vec<PlaceDto>,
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
    crate::host::load(model_dir, reference_path, threads)
}

/// One recitation, running on its own thread.
#[frb(opaque)]
pub struct Recitation {
    tx: Mutex<Option<mpsc::Sender<Cmd>>>,
    outbox: Arc<Mutex<Outbox>>,
}

use crate::host::{Cmd, Outbox};

/// Starts a session: memorization of `passage`, or free recitation without one. Attach [`Recitation::events`] before
/// pushing audio (events before that are kept for it).
pub fn start_recitation(passage: Option<PassageDto>) -> Result<Recitation> {
    let mut core = crate::host::make_core(passage)?;
    let (tx, rx) = mpsc::channel::<Cmd>();
    let outbox = Arc::new(Mutex::new(Outbox::default()));
    let out = outbox.clone();
    thread::Builder::new().name("waiya-recitation".into()).spawn(move || {
        let send = |events: Vec<EngineEvent>| out.lock().unwrap_or_else(|e| e.into_inner()).send(dtos(&events));
        let mut failed: Option<String> = None;
        for cmd in rx {
            match cmd {
                Cmd::Audio(samples, rate) => {
                    if failed.is_some() {
                        continue;
                    }
                    match core.push(&samples, rate) {
                        Ok(events) => send(events),
                        Err(e) => failed = Some(format!("{e:#}")),
                    }
                }
                Cmd::Finish(reply) => {
                    let result = match failed.take() {
                        Some(e) => Err(e),
                        None => core.end().map(send).map_err(|e| format!("{e:#}")),
                    };
                    out.lock().unwrap_or_else(|e| e.into_inner()).close();
                    let mistakes = core.mistakes().into_iter().map(EngineEvent::Checker).collect::<Vec<_>>();
                    let _ = reply.send(result.map(|_| dtos(&mistakes)));
                    break;
                }
            }
        }
    })?;
    Ok(Recitation { tx: Mutex::new(Some(tx)), outbox })
}

impl Recitation {
    /// The session's events, in order, until it finishes.
    pub fn events(&self, sink: StreamSink<EngineEventDto>) -> Result<()> {
        self.outbox.lock().unwrap_or_else(|e| e.into_inner()).attach(sink);
        Ok(())
    }

    /// Little-endian 16-bit mono PCM at `sample_rate`. Returns at once; the session's thread runs the model.
    #[frb(sync)]
    pub fn push_pcm16(&self, bytes: Vec<u8>, sample_rate: u32) -> Result<()> {
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(tx) = tx.as_ref() else { bail!("the recitation has finished") };
        tx.send(Cmd::Audio(pcm16le_to_f32(&bytes), sample_rate)).map_err(|_| anyhow!("the recitation has stopped"))
    }

    /// Ends the session: drains the audio, decides every open mistake, closes the event stream, and returns the
    /// mistakes (upstream `session.mistakes()`).
    pub fn finish(&self) -> Result<Vec<EngineEventDto>> {
        let Some(tx) = self.tx.lock().unwrap_or_else(|e| e.into_inner()).take() else { bail!("the recitation has finished") };
        let (reply, answer) = mpsc::channel();
        tx.send(Cmd::Finish(reply)).map_err(|_| anyhow!("the recitation has stopped"))?;
        answer.recv().map_err(|_| anyhow!("the recitation stopped without an answer"))?.map_err(|e| anyhow!(e))
    }
}

/// A value's serde name (`locked`, `wrong_word`, …), as upstream spells it.
fn name<T: Serialize>(t: &T) -> String {
    serde_json::to_value(t).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn word(w: &WordRef) -> WordDto {
    WordDto { surah: w.surah as u16, ayah: w.ayah as u16, word: w.word as u16 }
}

fn dtos(events: &[EngineEvent]) -> Vec<EngineEventDto> {
    events.iter().filter_map(dto).collect()
}

fn dto(e: &EngineEvent) -> Option<EngineEventDto> {
    let blank = |kind: &str, time_ms: f64| EngineEventDto {
        kind: kind.into(),
        time_ms,
        tracker_state: None,
        word: None,
        span_start: None,
        places: Vec::new(),
        expected: None,
        confidence: 0.0,
        withdrawn: Vec::new(),
        id: None,
        checker_state: None,
        error_class: None,
        location: None,
        expected_phonemes: None,
        observed_phonemes: None,
        due: false,
    };
    match e {
        EngineEvent::Position(p) => {
            let best = p.observed.first();
            Some(EngineEventDto {
                tracker_state: Some(name(&p.state)),
                word: best.map(|c| word(&c.word)),
                span_start: best.map(|c| word(&c.span.start)),
                places: if p.observed.len() > 1 {
                    p.observed.iter().map(|c| PlaceDto { start: word(&c.span.start), word: word(&c.word) }).collect()
                } else {
                    Vec::new()
                },
                expected: p.expected.as_ref().map(word),
                confidence: best.map_or(0.0, |c| c.confidence),
                withdrawn: p.withdrawn.iter().flatten().map(word).collect(),
                ..blank("position", p.time_ms)
            })
        }
        EngineEvent::Checker(c) => Some(EngineEventDto {
            id: Some(c.id.clone()),
            checker_state: Some(name(&c.state)),
            error_class: Some(name(&c.error_class)),
            location: Some(word(&c.location)),
            expected_phonemes: c.expected.clone(),
            observed_phonemes: c.observed.clone(),
            confidence: c.confidence,
            due: c.due.unwrap_or(false),
            ..blank("checker", c.time_ms)
        }),
        EngineEvent::Capabilities(_) => None,
    }
}
