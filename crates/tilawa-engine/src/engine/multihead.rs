//! Upstream `src/engine/multihead.ts`: the Tilawa-v2 multi-head rows, by frame.
//!
//! Frames are `i64`, rows are `Vec<f64>`. The 3-class heads are `Float32Array`s upstream, so they are `[f32; 3]` here
//! and the caller widens with `f64::from` where JS would read them (docs/PORTING.md).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use super::ctc::{ctc_nll, log_add};
use super::evidence::{AuxHeads, DecodedPhoneme, EvidenceError, MultiHeadPosteriors, PhonemeEvidence};
use crate::js;

/// Merges the word-boundary token into blank in one log-probability row: `p'_blank = p_blank + p_|`, `p'_| = 0`,
/// in log space (no exp underflow), then renormalized so the row sums to 1 in float64.
pub fn merge_boundary_into_blank(row: &[f64], boundary_id: usize) -> Vec<f64> {
    let mut out = row.to_vec();
    if boundary_id == 0 || boundary_id >= out.len() {
        return out;
    }
    out[0] = log_add(out[0], out[boundary_id]);
    out[boundary_id] = f64::NEG_INFINITY;
    let mut lse = f64::NEG_INFINITY;
    for &v in &out {
        lse = log_add(lse, v);
    }
    if lse.is_finite() && lse != 0.0 {
        for v in out.iter_mut() {
            *v -= lse;
        }
    }
    out
}

/// Shannon entropy, in nats, of one log-probability row.
pub fn row_entropy(row: &[f64]) -> f64 {
    let mut h = 0.0;
    for &lp in row {
        if lp > f64::NEG_INFINITY {
            h -= lp.exp() * lp;
        }
    }
    h
}

/// Splits `ref-v3` word-boundary tokens out of the decoded phonemes. The tracker and checker align phonemes only;
/// the boundary is timing, returned as the frame where each `|` run started. No-op (the same evidence, borrowed)
/// without one.
pub fn split_boundaries(evidence: &PhonemeEvidence, boundary: Option<char>) -> (Cow<'_, PhonemeEvidence>, Vec<i64>) {
    let is_boundary = |p: &DecodedPhoneme| {
        let mut it = p.p.chars();
        boundary.is_some() && it.next() == boundary && it.next().is_none()
    };
    if boundary.is_none() || !evidence.phonemes.iter().any(is_boundary) {
        return (Cow::Borrowed(evidence), Vec::new());
    }
    let mut phonemes: Vec<DecodedPhoneme> = Vec::new();
    let mut boundaries: Vec<i64> = Vec::new();
    for p in &evidence.phonemes {
        if is_boundary(p) {
            boundaries.push(p.start);
        } else {
            phonemes.push(p.clone());
        }
    }
    let mut out = evidence.clone();
    out.phonemes = phonemes;
    (Cow::Owned(out), boundaries)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FrameStats {
    /// Mean per-frame entropy of the final head, nats.
    pub entropy: Option<f64>,
    /// Mean and minimum `conf` probability over the 20 ms frames inside the span.
    pub conf_mean: Option<f64>,
    pub conf_min: Option<f64>,
    /// Mean local SNR, dB.
    pub snr: Option<f64>,
    /// Mean `speech_state` class probabilities over the 20 ms frames inside the span.
    pub silence_mean: Option<f64>,
    pub speech_mean: Option<f64>,
    pub non_speech_mean: Option<f64>,
}

/// The 20 ms heads stored as 3-class probability rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThreeClassHead {
    SpeechState = 0,
    Tafkheem = 1,
    Ghunna = 2,
    Qalqalah = 3,
}

impl ThreeClassHead {
    fn column<'a>(self, a: &'a AuxHeads) -> &'a Option<Vec<f64>> {
        match self {
            ThreeClassHead::SpeechState => &a.speech_state,
            ThreeClassHead::Tafkheem => &a.tafkheem,
            ThreeClassHead::Ghunna => &a.ghunna,
            ThreeClassHead::Qalqalah => &a.qalqalah,
        }
    }
}

const THREE_CLASS: [ThreeClassHead; 4] = [ThreeClassHead::SpeechState, ThreeClassHead::Tafkheem, ThreeClassHead::Ghunna, ThreeClassHead::Qalqalah];

/// Which heads the session has carried; sticky, so dropping old rows never turns a feature off.
#[derive(Debug, Default, Clone, Copy)]
struct Seen {
    inter1: bool,
    conf: bool,
    snr: bool,
    timing: bool,
    gem: bool,
    speech_state: bool,
    articulatory: bool,
}

fn non_empty(v: &Option<Vec<f64>>) -> bool {
    v.as_ref().is_some_and(|v| !v.is_empty())
}

/// Multi-head rows accumulated across a session, by absolute frame. Each head is optional: rows a chunk did not carry
/// read as absent (`None`), never as zeros.
#[derive(Debug, Default)]
pub struct HeadFrames {
    boundary_id: Option<usize>,
    inter1: HashMap<i64, Arc<[f64]>>,
    snr: HashMap<i64, f64>,
    conf: HashMap<i64, f64>,
    gem: HashMap<i64, f64>,
    boundary: HashMap<i64, f64>,
    timing: HashMap<i64, Vec<f64>>,
    three: [HashMap<i64, [f32; 3]>; 4],
    vocab: usize,
    seen: Seen,
    /// Latest aux (20 ms) frame + 1 seen; the right edge delayed duration checks wait on.
    pub aux_end: i64,
    pub end: i64,
}

impl HeadFrames {
    pub fn new(boundary_id: Option<usize>) -> Self {
        HeadFrames { boundary_id, ..Default::default() }
    }

    pub fn has_inter1(&self) -> bool {
        self.seen.inter1
    }
    pub fn has_conf(&self) -> bool {
        self.seen.conf
    }
    pub fn has_snr(&self) -> bool {
        self.seen.snr
    }
    pub fn has_timing(&self) -> bool {
        self.seen.timing
    }
    pub fn has_speech_state(&self) -> bool {
        self.seen.speech_state
    }
    /// Any of the `tafkheem`, `ghunna`, `qalqalah` heads.
    pub fn has_articulatory(&self) -> bool {
        self.seen.articulatory
    }
    pub fn has_any(&self) -> bool {
        let s = &self.seen;
        s.inter1 || s.conf || s.snr || s.timing || s.gem || s.speech_state || s.articulatory
    }

    pub fn append(&mut self, h: &MultiHeadPosteriors) -> Result<(), EvidenceError> {
        if self.vocab != 0 && h.vocab != self.vocab {
            return Err(EvidenceError(format!("Head vocab changed from {} to {} within a session", self.vocab, h.vocab)));
        }
        self.vocab = h.vocab;
        let v = h.vocab;
        if non_empty(&h.inter1) {
            self.seen.inter1 = true;
        }
        if non_empty(&h.snr) {
            self.seen.snr = true;
        }
        if let Some(a) = &h.aux {
            if non_empty(&a.conf) {
                self.seen.conf = true;
            }
            if non_empty(&a.timing) {
                self.seen.timing = true;
            }
            if non_empty(&a.gem) {
                self.seen.gem = true;
            }
            if non_empty(&a.speech_state) {
                self.seen.speech_state = true;
            }
            if non_empty(&a.tafkheem) || non_empty(&a.ghunna) || non_empty(&a.qalqalah) {
                self.seen.articulatory = true;
            }
        }
        if let Some(inter1) = &h.inter1 {
            if inter1.len() as i64 != h.n_frames * v as i64 {
                return Err(EvidenceError(format!("inter1 holds {} values, expected nFrames x vocab = {}", inter1.len(), h.n_frames * v as i64)));
            }
        }
        for t in 0..h.n_frames {
            let f = h.start_frame + t;
            if let Some(inter1) = &h.inter1 {
                let tu = t as usize;
                let row = &inter1[tu * v..tu * v + v];
                let row: Arc<[f64]> = match self.boundary_id {
                    None => row.into(),
                    Some(b) => merge_boundary_into_blank(row, b).into(),
                };
                self.inter1.insert(f, row);
            }
            if let Some(snr) = &h.snr {
                if (t as usize) < snr.len() {
                    self.snr.insert(f, snr[t as usize]);
                }
            }
        }
        self.end = self.end.max(h.start_frame + h.n_frames);
        let Some(a) = &h.aux else { return Ok(()) };
        for t in 0..a.n_frames {
            let f = a.start_frame + t;
            let tu = t as usize;
            if let Some(c) = &a.conf {
                if tu < c.len() {
                    self.conf.insert(f, c[tu]);
                }
            }
            if let Some(g) = &a.gem {
                if tu < g.len() {
                    self.gem.insert(f, g[tu]);
                }
            }
            if let Some(b) = &a.boundary {
                if tu < b.len() {
                    self.boundary.insert(f, b[tu]);
                }
            }
            if let Some(timing) = &a.timing {
                if timing.len() >= (tu + 1) * v {
                    self.timing.insert(f, timing[tu * v..tu * v + v].to_vec());
                }
            }
            for k in THREE_CLASS {
                if let Some(vals) = k.column(a) {
                    if vals.len() >= (tu + 1) * 3 {
                        self.three[k as usize].insert(f, [vals[3 * tu] as f32, vals[3 * tu + 1] as f32, vals[3 * tu + 2] as f32]);
                    }
                }
            }
        }
        self.aux_end = self.aux_end.max(a.start_frame + a.n_frames);
        Ok(())
    }

    /// Forget 40 ms rows before `frame` (and their 20 ms rows).
    pub fn drop_before(&mut self, frame: i64) {
        self.inter1.retain(|&f, _| f >= frame);
        self.snr.retain(|&f, _| f >= frame);
        let aux = 2 * frame;
        self.conf.retain(|&f, _| f >= aux);
        self.gem.retain(|&f, _| f >= aux);
        self.boundary.retain(|&f, _| f >= aux);
        self.timing.retain(|&f, _| f >= aux);
        for m in self.three.iter_mut() {
            m.retain(|&f, _| f >= aux);
        }
    }

    /// Early-layer row with `|` merged into blank; `None` when absent.
    pub fn inter1_row(&self, frame: i64) -> Option<&[f64]> {
        self.inter1.get(&frame).map(|r| &r[..])
    }

    /// CTC NLL on the early-layer head over `[from, to)`; `None` when any row is missing.
    pub fn inter1_nll(&self, labels: &[usize], from: i64, to: i64) -> Option<f64> {
        for f in from..to {
            if !self.inter1.contains_key(&f) {
                return None;
            }
        }
        Some(ctc_nll(|f| self.inter1[&f].clone(), labels, from, to, None, None))
    }

    pub fn timing_row(&self, aux_frame: i64) -> Option<&[f64]> {
        self.timing.get(&aux_frame).map(|r| &r[..])
    }
    pub fn gem_at(&self, aux_frame: i64) -> Option<f64> {
        self.gem.get(&aux_frame).copied()
    }
    /// P(word boundary / unit onset) at a 20 ms frame.
    pub fn boundary_at(&self, aux_frame: i64) -> Option<f64> {
        self.boundary.get(&aux_frame).copied()
    }
    /// `[pSilence, pSpeech, pNonSpeech]` at a 20 ms frame.
    pub fn speech_state_at(&self, aux_frame: i64) -> Option<[f32; 3]> {
        self.three[ThreeClassHead::SpeechState as usize].get(&aux_frame).copied()
    }
    /// `ref-v3` `aux_schema` class probabilities at a 20 ms frame: tafkheem `[moraqaq, low_mofakham, mofakham]`.
    pub fn tafkheem_at(&self, aux_frame: i64) -> Option<[f32; 3]> {
        self.three[ThreeClassHead::Tafkheem as usize].get(&aux_frame).copied()
    }
    /// `[none, nasal, held]`.
    pub fn ghunna_at(&self, aux_frame: i64) -> Option<[f32; 3]> {
        self.three[ThreeClassHead::Ghunna as usize].get(&aux_frame).copied()
    }
    /// `[none, sughra, kubra]`.
    pub fn qalqalah_at(&self, aux_frame: i64) -> Option<[f32; 3]> {
        self.three[ThreeClassHead::Qalqalah as usize].get(&aux_frame).copied()
    }

    /// Longest run of contiguous 20 ms frames with `P(silence) >= silenceThreshold` inside the 40 ms frames
    /// `[from, to)`, in ms. A frame without a row breaks the run. `None` without the `speech_state` head.
    /// `silence_threshold: None` is upstream's default, 0.6.
    pub fn max_silence_span_ms(&self, from: i64, to: i64, silence_threshold: Option<f64>) -> Option<f64> {
        if !self.seen.speech_state {
            return None;
        }
        let silence_threshold = silence_threshold.unwrap_or(0.6);
        let (mut best, mut run) = (0i64, 0i64);
        for f in (2 * from)..(2 * to) {
            let r = self.three[ThreeClassHead::SpeechState as usize].get(&f);
            run = match r {
                Some(r) if f64::from(r[0]) >= silence_threshold => run + 1,
                _ => 0,
            };
            best = best.max(run);
        }
        Some((best * 20) as f64)
    }

    /// `conf`, SNR and `speech_state` over the 40 ms frames `[from, to)`; fields stay `None` where the head is absent.
    pub fn stats(&self, from: i64, to: i64) -> FrameStats {
        let mut out = FrameStats::default();
        let (mut n, mut sum, mut min) = (0usize, 0.0f64, f64::INFINITY);
        for f in (2 * from)..(2 * to) {
            let Some(&c) = self.conf.get(&f) else { continue };
            n += 1;
            sum += c;
            min = js::min(min, c);
        }
        if n > 0 {
            out.conf_mean = Some(sum / n as f64);
            out.conf_min = Some(min);
        }
        let (mut m, mut s) = (0usize, 0.0f64);
        for f in from..to {
            let Some(&v) = self.snr.get(&f) else { continue };
            m += 1;
            s += v;
        }
        if m > 0 {
            out.snr = Some(s / m as f64);
        }
        let mut k = 0usize;
        let mut ss = [0.0f64; 3];
        for f in (2 * from)..(2 * to) {
            let Some(r) = self.three[ThreeClassHead::SpeechState as usize].get(&f) else { continue };
            k += 1;
            for i in 0..3 {
                ss[i] += f64::from(r[i]);
            }
        }
        if k > 0 {
            let kf = k as f64;
            out.silence_mean = Some(ss[0] / kf);
            out.speech_mean = Some(ss[1] / kf);
            out.non_speech_mean = Some(ss[2] / kf);
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuxKey {
    Timing = 0,
    Gem,
    Boundary,
    Conf,
    SpeechState,
    Tafkheem,
    Ghunna,
    Qalqalah,
}

/// Upstream's `Object.keys(AUX_WIDTH)` order.
const AUX_KEYS: [AuxKey; 8] =
    [AuxKey::Timing, AuxKey::Gem, AuxKey::Boundary, AuxKey::Conf, AuxKey::SpeechState, AuxKey::Tafkheem, AuxKey::Ghunna, AuxKey::Qalqalah];

impl AuxKey {
    /// `AUX_WIDTH[k]`: `None` is `"vocab"`, `Some(w)` a fixed width.
    fn width(self) -> Option<usize> {
        match self {
            AuxKey::Timing => None,
            AuxKey::Gem | AuxKey::Boundary | AuxKey::Conf => Some(1),
            _ => Some(3),
        }
    }

    fn column(self, a: &AuxHeads) -> &Option<Vec<f64>> {
        match self {
            AuxKey::Timing => &a.timing,
            AuxKey::Gem => &a.gem,
            AuxKey::Boundary => &a.boundary,
            AuxKey::Conf => &a.conf,
            AuxKey::SpeechState => &a.speech_state,
            AuxKey::Tafkheem => &a.tafkheem,
            AuxKey::Ghunna => &a.ghunna,
            AuxKey::Qalqalah => &a.qalqalah,
        }
    }

    fn set(self, a: &mut AuxHeads, rows: Vec<f64>) {
        let slot = match self {
            AuxKey::Timing => &mut a.timing,
            AuxKey::Gem => &mut a.gem,
            AuxKey::Boundary => &mut a.boundary,
            AuxKey::Conf => &mut a.conf,
            AuxKey::SpeechState => &mut a.speech_state,
            AuxKey::Tafkheem => &mut a.tafkheem,
            AuxKey::Ghunna => &mut a.ghunna,
            AuxKey::Qalqalah => &mut a.qalqalah,
        };
        *slot = Some(rows);
    }
}

/// Contiguous multi-head rows, appended per frame and cut into chunks of whole 40 ms frames (with their two 20 ms
/// frames each). The listener builds its chunks with it, and rechunking (the session's evidence grid) keeps the heads
/// aligned with `posteriors`.
#[derive(Debug)]
pub struct HeadsBuffer {
    pub start_frame: i64,
    pub vocab: usize,
    inter1: Option<Vec<f64>>,
    snr: Option<Vec<f64>>,
    aux: [Option<Vec<f64>>; 8],
    frames: i64,
}

impl Default for HeadsBuffer {
    fn default() -> Self {
        HeadsBuffer { start_frame: -1, vocab: 0, inter1: None, snr: None, aux: Default::default(), frames: 0 }
    }
}

impl HeadsBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn length(&self) -> i64 {
        self.frames
    }

    pub fn add(&mut self, h: &MultiHeadPosteriors) {
        if self.start_frame < 0 {
            self.start_frame = h.start_frame;
        }
        self.vocab = h.vocab;
        if let Some(v) = &h.inter1 {
            self.inter1.get_or_insert_with(Vec::new).extend_from_slice(v);
        }
        if let Some(v) = &h.snr {
            self.snr.get_or_insert_with(Vec::new).extend_from_slice(v);
        }
        if let Some(a) = &h.aux {
            for k in AUX_KEYS {
                if let Some(v) = k.column(a) {
                    self.aux[k as usize].get_or_insert_with(Vec::new).extend_from_slice(v);
                }
            }
        }
        self.frames += h.n_frames;
    }

    /// The first `n` 40 ms frames (fewer if not held), removed from the buffer; `None` when nothing is held.
    pub fn take(&mut self, n: i64) -> Option<MultiHeadPosteriors> {
        if self.start_frame < 0 || self.frames == 0 {
            return None;
        }
        let n = n.min(self.frames).max(0);
        let v = self.vocab;
        let mut out = MultiHeadPosteriors { start_frame: self.start_frame, n_frames: n, vocab: v, inter1: None, snr: None, aux: None };
        let splice = |buf: &mut Vec<f64>, count: usize| -> Vec<f64> { buf.drain(..count.min(buf.len())).collect() };
        if let Some(buf) = &mut self.inter1 {
            out.inter1 = Some(splice(buf, n as usize * v));
        }
        if let Some(buf) = &mut self.snr {
            out.snr = Some(splice(buf, n as usize));
        }
        if AUX_KEYS.iter().any(|&k| self.aux[k as usize].is_some()) {
            let mut aux = AuxHeads { start_frame: 2 * self.start_frame, n_frames: 2 * n, ..Default::default() };
            for k in AUX_KEYS {
                let Some(buf) = &mut self.aux[k as usize] else { continue };
                let w = k.width().unwrap_or(v);
                let rows = splice(buf, 2 * n as usize * w);
                // JS divides: `rows.length / w` is whole whenever the buffer holds whole rows.
                aux.n_frames = aux.n_frames.min((rows.len() / w.max(1)) as i64);
                k.set(&mut aux, rows);
            }
            out.aux = Some(aux);
        }
        self.start_frame += n;
        self.frames -= n;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heads(start: i64, n: i64, vocab: usize) -> MultiHeadPosteriors {
        let rows = (n as usize) * vocab;
        MultiHeadPosteriors {
            start_frame: start,
            n_frames: n,
            vocab,
            inter1: Some((0..rows).map(|i| -(i as f64) * 0.1).collect()),
            snr: Some((0..n).map(|i| 10.0 + i as f64).collect()),
            aux: Some(AuxHeads {
                start_frame: 2 * start,
                n_frames: 2 * n,
                conf: Some((0..2 * n).map(|i| 0.5 + i as f64 * 0.01).collect()),
                speech_state: Some((0..2 * n * 3).map(|i| (i % 3) as f64 * 0.25).collect()),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn heads_buffer_adds_and_takes_whole_frames() {
        let mut b = HeadsBuffer::new();
        assert!(b.take(1).is_none());
        b.add(&heads(10, 3, 4));
        b.add(&heads(13, 2, 4));
        assert_eq!((b.start_frame, b.length()), (10, 5));
        let t = b.take(4).unwrap();
        assert_eq!((t.start_frame, t.n_frames, t.inter1.as_ref().unwrap().len(), t.snr.as_ref().unwrap().len()), (10, 4, 16, 4));
        let a = t.aux.unwrap();
        assert_eq!((a.start_frame, a.n_frames, a.conf.unwrap().len(), a.speech_state.unwrap().len()), (20, 8, 8, 24));
        assert_eq!((b.start_frame, b.length()), (14, 1));
        let rest = b.take(10).unwrap();
        assert_eq!(rest.n_frames, 1);
        assert_eq!(b.length(), 0);
    }

    #[test]
    fn head_frames_keep_rows_and_stats() {
        let mut hf = HeadFrames::new(None);
        hf.append(&heads(0, 4, 3)).unwrap();
        assert!(hf.has_inter1() && hf.has_conf() && hf.has_speech_state() && !hf.has_timing());
        assert_eq!(hf.end, 4);
        assert_eq!(hf.aux_end, 8);
        assert_eq!(hf.inter1_row(2).unwrap().len(), 3);
        assert!(hf.inter1_nll(&[1], 0, 4).is_some());
        assert!(hf.inter1_nll(&[1], 0, 5).is_none());
        let s = hf.stats(0, 2);
        assert!((s.conf_mean.unwrap() - 0.515).abs() < 1e-12);
        assert_eq!(s.snr, Some(10.5));
        hf.drop_before(2);
        assert!(hf.inter1_row(1).is_none() && hf.inter1_row(2).is_some());
        assert!(hf.append(&heads(4, 1, 5)).is_err());
    }

    #[test]
    fn boundary_merge_keeps_the_row_normalised() {
        let row: Vec<f64> = [0.5f64, 0.25, 0.25].iter().map(|p| p.ln()).collect();
        let merged = merge_boundary_into_blank(&row, 1);
        assert_eq!(merged[1], f64::NEG_INFINITY);
        assert!((merged[0].exp() - 0.75).abs() < 1e-12);
    }
}
