//! Upstream `src/runtime/listener.ts`: the streaming phoneme listener. Fbank, then the streaming Zipformer one window
//! at a time, then a greedy CTC decode. A chunk covers every frame decoded so far. A token run cut by a window's end is
//! emitted with that window, its end frame where the window ended.

use std::collections::HashMap;

use crate::engine::evidence::{AuxHeads, DecodedPhoneme, MultiHeadPosteriors, PhonemeEvidence, TopKPosteriors};
use crate::engine::multihead::HeadsBuffer;
use crate::js;
use crate::runtime::audio::Resampler;
use crate::runtime::fbank::Fbank;
use crate::runtime::model::{BackendError, InferenceBackend, ModelManifest, Tensor, TensorData};
use crate::runtime::snr::SnrEstimator;

/// Upstream `ListenerOptions`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListenerOptions {
    /// Attach per-frame top-k posteriors to each chunk: the checker's local-window check reads them. Default false;
    /// sessions turn it on.
    pub posteriors: bool,
    pub top_k: Option<usize>,
    /// Attach a Tilawa-v2 multi-head model's extra outputs plus a per-frame local SNR as `evidence.heads`. Default:
    /// with `posteriors`. A single-head model has none, and its evidence is unchanged.
    pub heads: Option<bool>,
}

/// Tilawa-v2 head names in one streaming graph (`modal/v2_student_export.py`).
pub const V2_HEADS: [&str; 9] =
    ["inter1_log_probs", "timing_log_probs", "gem", "boundary", "conf", "speech_state", "tafkheem", "ghunna", "qalqalah"];

/// Whether a graph's outputs include any Tilawa-v2 head.
pub fn is_multi_head(outputs: &HashMap<String, Tensor>) -> bool {
    V2_HEADS.iter().any(|h| outputs.contains_key(*h))
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

fn softmax3(d: &[f32]) -> Vec<f64> {
    let mut o = Vec::with_capacity(d.len());
    let mut i = 0;
    while i + 3 <= d.len() {
        let (a, b, c) = (f64::from(d[i]), f64::from(d[i + 1]), f64::from(d[i + 2]));
        let m = js::max(js::max(a, b), c);
        let e = [(a - m).exp(), (b - m).exp(), (c - m).exp()];
        let z = e[0] + e[1] + e[2];
        o.extend([e[0] / z, e[1] / z, e[2] / z]);
        i += 3;
    }
    o
}

/// Upstream `Listener` (`createListener`).
pub struct Listener {
    model: Box<dyn InferenceBackend + Send>,
    m: ModelManifest,
    tokens: Vec<char>,
    k: usize,
    posteriors: bool,
    fbank: Fbank,
    vocab: usize,
    resampler: Option<Resampler>,
    states: Vec<(String, Tensor)>,
    feats: Vec<Vec<f32>>,
    consumed: usize,
    fbank_frames: i64,
    /// Output frames decoded so far, and the first frame not yet emitted.
    out_frames: i64,
    emitted: i64,
    prev: usize,
    open: Option<DecodedPhoneme>,
    /// The run at the end of the previous window was emitted; its continuation is the same phoneme.
    carried: bool,
    done: Vec<DecodedPhoneme>,
    ids: Vec<usize>,
    probs: Vec<f64>,
    want_heads: bool,
    /// Set at the first window whose outputs carry a v2 head.
    multi: bool,
    heads: HeadsBuffer,
    snr: SnrEstimator,
    /// SNR of every fbank frame not yet folded into a 40 ms frame.
    snr_frames: Vec<f64>,
    snr_from: i64,
}

impl Listener {
    pub fn new(model: Box<dyn InferenceBackend + Send>, manifest: ModelManifest, options: ListenerOptions) -> Self {
        let states = manifest.states.iter().map(|s| (s.name.clone(), Tensor::zeros(s.dtype, &s.shape))).collect();
        let tokens: Vec<char> = manifest.tokens.chars().collect();
        Self {
            model,
            vocab: tokens.len() + 1,
            tokens,
            k: options.top_k.unwrap_or(5),
            posteriors: options.posteriors,
            fbank: Fbank::default(),
            resampler: None,
            states,
            feats: Vec::new(),
            consumed: 0,
            fbank_frames: 0,
            out_frames: 0,
            emitted: 0,
            prev: 0,
            open: None,
            carried: false,
            done: Vec::new(),
            ids: Vec::new(),
            probs: Vec::new(),
            want_heads: options.heads.unwrap_or(options.posteriors),
            multi: false,
            heads: HeadsBuffer::new(),
            snr: SnrEstimator::default(),
            snr_frames: Vec::new(),
            snr_from: 0,
            m: manifest,
        }
    }

    /// Fbank frames consumed so far; audio time is `frames * 10 ms`.
    pub fn frames(&self) -> i64 {
        self.fbank_frames
    }

    /// Output frames before this one are final: every phoneme starting earlier has been returned.
    pub fn decoded(&self) -> i64 {
        self.emitted
    }

    /// The v2 rows of the `n` 40 ms frames this window keeps, at 40 ms frame `at`.
    fn collect_heads(&mut self, out: &HashMap<String, Tensor>, n: i64, at: i64) {
        let vocab = self.vocab;
        let rows = |name: &str, w: usize, frames: i64, map: Option<&dyn Fn(&[f32]) -> Vec<f64>>| -> Option<Vec<f64>> {
            let t = out.get(name)?.f32()?;
            let d = &t[..(frames as usize * w).min(t.len())];
            Some(match map {
                Some(f) => f(d),
                None => d.iter().map(|&x| f64::from(x)).collect(),
            })
        };
        let inter1 = rows("inter1_log_probs", vocab, n, None);
        // Output frame t covers fbank frames 4t..4t+3; a frame past the audio reads 0 dB.
        let snr: Vec<f64> = (0..n)
            .map(|t| {
                let a = 4 * (at + t) - self.snr_from;
                let (lo, hi) = (a.max(0) as usize, (a + 4).max(0) as usize);
                let xs = &self.snr_frames[lo.min(self.snr_frames.len())..hi.min(self.snr_frames.len())];
                if xs.is_empty() { 0.0 } else { xs.iter().fold(0.0, |x, y| x + y) / xs.len() as f64 }
            })
            .collect();
        let drop = 4 * (at + n) - self.snr_from;
        if drop > 0 {
            self.snr_frames.drain(..(drop as usize).min(self.snr_frames.len()));
            self.snr_from += drop;
        }
        let n_aux = 2 * n;
        let gem = |d: &[f32]| {
            let mut o = Vec::new();
            let mut i = 0;
            while i + 2 <= d.len() {
                o.push(sigmoid(f64::from(d[i + 1]) - f64::from(d[i])));
                i += 2;
            }
            o
        };
        let each_sigmoid = |d: &[f32]| d.iter().map(|&x| sigmoid(f64::from(x))).collect();
        let aux = AuxHeads {
            start_frame: 2 * at,
            n_frames: n_aux,
            timing: rows("timing_log_probs", vocab, n_aux, None),
            gem: rows("gem", 2, n_aux, Some(&gem)),
            boundary: rows("boundary", 1, n_aux, Some(&each_sigmoid)),
            conf: rows("conf", 1, n_aux, Some(&each_sigmoid)),
            speech_state: rows("speech_state", 3, n_aux, Some(&softmax3)),
            tafkheem: rows("tafkheem", 3, n_aux, Some(&softmax3)),
            ghunna: rows("ghunna", 3, n_aux, Some(&softmax3)),
            qalqalah: rows("qalqalah", 3, n_aux, Some(&softmax3)),
        };
        let any_aux = aux.timing.is_some()
            || aux.gem.is_some()
            || aux.boundary.is_some()
            || aux.conf.is_some()
            || aux.speech_state.is_some()
            || aux.tafkheem.is_some()
            || aux.ghunna.is_some()
            || aux.qalqalah.is_some();
        let h = MultiHeadPosteriors { start_frame: at, n_frames: n, vocab, inter1, snr: Some(snr), aux: any_aux.then_some(aux) };
        self.heads.add(&h);
    }

    fn step(&mut self, window: &[Vec<f32>], keep: f64) -> Result<(), BackendError> {
        let mels = self.m.fbank.mels;
        let mut x = vec![0f32; self.m.window * mels];
        for (i, f) in window.iter().enumerate() {
            x[i * mels..(i + 1) * mels].copy_from_slice(f);
        }
        let mut feeds = Vec::with_capacity(self.states.len() + 1);
        feeds.push(("x".to_owned(), Tensor { data: TensorData::F32(x), dims: vec![1, self.m.window as i64, mels as i64] }));
        feeds.append(&mut self.states);
        let mut out = self.model.run(feeds)?;
        for s in &self.m.states {
            let t = out.remove(&format!("new_{}", s.name)).ok_or_else(|| format!("no output new_{}", s.name))?;
            self.states.push((s.name.clone(), t));
        }
        let lp: Vec<f32> = out.get("log_probs").and_then(Tensor::f32).ok_or("no output log_probs")?.to_vec();
        let n = js::min(keep, (lp.len() / self.vocab) as f64) as i64;
        self.multi = self.multi || is_multi_head(&out);
        if self.multi && self.want_heads {
            self.collect_heads(&out, n, self.out_frames);
        } else {
            self.snr_frames.clear();
        }
        for t in 0..n as usize {
            let row = &lp[t * self.vocab..(t + 1) * self.vocab];
            let top = top_k(row, self.k);
            if self.posteriors {
                for &(id, p) in &top {
                    self.ids.push(id);
                    self.probs.push(round4(p));
                }
            }
            let (id, p) = top[0];
            let frame = self.out_frames + t as i64;
            if id != 0 && id == self.prev && self.open.is_some() {
                let open = self.open.as_mut().unwrap();
                open.end = frame;
                open.conf = js::max(open.conf, round4(p));
            } else if !(id != 0 && id == self.prev && self.carried) {
                if let Some(o) = self.open.take() {
                    self.done.push(o);
                }
                self.open = (id != 0).then(|| DecodedPhoneme {
                    p: self.tokens[id - 1].to_string(),
                    start: frame,
                    end: frame,
                    conf: round4(p),
                    seam_insertions: None,
                });
                self.carried = false;
            }
            if id != self.prev {
                self.carried = false;
            }
            self.prev = id;
        }
        self.out_frames += n;
        // A run still open at the window's end goes out with it: continuing it in the next window can't change the
        // token.
        if let Some(o) = self.open.take() {
            self.done.push(o);
            self.carried = true;
        }
        Ok(())
    }

    fn flush(&mut self, is_final: bool) -> Option<PhonemeEvidence> {
        if is_final {
            if let Some(o) = self.open.take() {
                self.done.push(o);
            }
        }
        let until = self.open.as_ref().map_or(self.out_frames, |o| o.start);
        if until <= self.emitted && self.done.is_empty() {
            return None;
        }
        let mut e = PhonemeEvidence {
            inventory: self.m.inventory.clone(),
            frame_ms: f64::from(self.m.frame_ms),
            phonemes: std::mem::take(&mut self.done),
            posteriors: None,
            heads: None,
            decoded_to: None,
        };
        if self.posteriors {
            let n = (until - self.emitted) as usize;
            let take = (n * self.k).min(self.ids.len());
            e.posteriors = Some(TopKPosteriors {
                k: self.k,
                start_frame: self.emitted,
                n_frames: n as i64,
                ids: self.ids.drain(..take).collect(),
                probs: self.probs.drain(..take).collect(),
            });
        }
        if self.multi && self.want_heads {
            e.heads = self.heads.take(until - self.emitted);
        }
        self.emitted = until;
        Some(e)
    }

    fn outputs_for(frames: i64) -> i64 {
        (((frames - 7) as f64 / 2.0).floor() as i64 + 1).div_euclid(2)
    }

    fn drain(&mut self) -> Result<(), BackendError> {
        while self.feats.len() - self.consumed >= self.m.window {
            let window: Vec<Vec<f32>> = self.feats[self.consumed..self.consumed + self.m.window].to_vec();
            self.step(&window, f64::INFINITY)?;
            self.consumed += self.m.shift;
        }
        if self.consumed > 4 * self.m.window {
            self.feats.drain(..self.consumed);
            self.consumed = 0;
        }
        Ok(())
    }

    fn take_frames(&mut self, f: Vec<Vec<f32>>) {
        self.fbank_frames += f.len() as i64;
        if self.want_heads && (self.multi || self.out_frames == 0) {
            for x in &f {
                let v = self.snr.push(x);
                self.snr_frames.push(v);
            }
        }
        self.feats.extend(f);
    }

    /// Audio at any sample rate; returns the evidence that became final, or None when none did.
    pub fn push(&mut self, samples: &[f32], sample_rate: u32) -> Result<Option<PhonemeEvidence>, BackendError> {
        let resampled;
        let samples = if sample_rate != self.m.sample_rate {
            if self.resampler.as_ref().is_none_or(|r| r.from != sample_rate) {
                self.resampler = Some(Resampler::new(sample_rate, self.m.sample_rate));
            }
            resampled = self.resampler.as_mut().unwrap().push(samples);
            &resampled[..]
        } else {
            samples
        };
        let f = self.fbank.push(samples);
        self.take_frames(f);
        self.drain()?;
        Ok(self.flush(false))
    }

    /// Pads and drains the stream: the rest of the evidence.
    pub fn end(&mut self) -> Result<Option<PhonemeEvidence>, BackendError> {
        if let Some(r) = self.resampler.as_mut() {
            let tail = r.flush();
            let f = self.fbank.push(&tail);
            self.take_frames(f);
        }
        let total = Self::outputs_for(self.fbank_frames);
        let pad = vec![self.m.fbank.pad_value; self.m.fbank.mels];
        while self.out_frames < total {
            while self.feats.len() - self.consumed < self.m.window {
                self.feats.push(pad.clone());
            }
            let window: Vec<Vec<f32>> = self.feats[self.consumed..self.consumed + self.m.window].to_vec();
            self.step(&window, (total - self.out_frames) as f64)?;
            self.consumed += self.m.shift;
        }
        Ok(self.flush(true))
    }
}

use crate::js::math_round;

/// Upstream `round4`: four decimals, as the listener rounds confidences and posteriors.
pub fn round4(x: f64) -> f64 {
    math_round(x * 1e4) / 1e4
}

/// Upstream `topK`: the `k` best entries of a row of log-probabilities, best first, as `(index, probability)`.
///
/// Of equal values the earlier index comes first, as upstream's insertion keeps it. Upstream never calls it with
/// `k == 0` (it would throw there); this returns an empty list.
pub fn top_k(row: &[f32], k: usize) -> Vec<(usize, f64)> {
    let mut best: Vec<(usize, f64)> = Vec::with_capacity(k);
    if k == 0 {
        return best;
    }
    for (i, &v) in row.iter().enumerate() {
        // A Float32Array element read in JavaScript is an f64.
        let v = f64::from(v);
        if best.len() < k || v > best[best.len() - 1].1 {
            let mut j = if best.len() < k { best.len() } else { k - 1 };
            if best.len() < k {
                best.push((i, v));
            }
            while j > 0 && best[j - 1].1 < v {
                best[j] = best[j - 1];
                j -= 1;
            }
            best[j] = (i, v);
        }
    }
    best.into_iter().map(|(i, v)| (i, v.exp())).collect()
}

#[cfg(test)]
mod tests {
    use super::{round4, top_k};

    fn ln(p: f32) -> f32 {
        p.ln()
    }

    #[test]
    fn top_k_is_best_first_with_earlier_index_on_ties() {
        let got = top_k(&[ln(0.1), ln(0.5), ln(0.2), ln(0.5)], 2);
        assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), [1, 3]);
        assert!((got[0].1 - 0.5).abs() < 1e-6 && (got[1].1 - 0.5).abs() < 1e-6);
    }

    #[test]
    fn top_k_returns_the_whole_row_when_k_is_larger() {
        let got = top_k(&[ln(0.2), ln(0.7)], 5);
        assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), [1, 0]);
    }

    #[test]
    fn round4_keeps_four_decimals() {
        assert_eq!(round4(1.0 / 3.0), 0.3333);
        assert_eq!(round4(2.0 / 3.0), 0.6667);
        assert_eq!(round4(-0.000_05), -0.0);
    }
}
