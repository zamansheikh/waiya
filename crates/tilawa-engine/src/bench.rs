//! Phase 0 measurements (`docs/PLAN.md`): stream windows of deterministic input through a backend, carrying the
//! model's states from call to call as the listener does, and time each call. Not a port of upstream code.

use std::time::Instant;

use crate::runtime::model::{BackendError, InferenceBackend, ModelManifest, Tensor, TensorData};

/// Deterministic stand-in features: a 32-bit LCG scaled to the range log-mel fbank values live in (-15..5).
/// `parity/infer.mjs` generates the same numbers, bit for bit.
pub struct Features(u32);

impl Features {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub fn next_value(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(self.0) / 4_294_967_296.0 * 20.0 - 15.0) as f32
    }

    /// One call's input `x`: `[1, window, mels]`.
    pub fn window(&mut self, m: &ModelManifest) -> Tensor {
        let n = m.window * m.fbank.mels;
        let data = (0..n).map(|_| self.next_value()).collect();
        Tensor { data: TensorData::F32(data), dims: vec![1, m.window as i64, m.fbank.mels as i64] }
    }
}

/// What one streamed run measured.
#[derive(Debug, Clone)]
pub struct Run {
    /// Milliseconds each call took, in order.
    pub call_ms: Vec<f64>,
    /// `log_probs` of the first calls, kept for comparing backends (`keep` of them).
    pub log_probs: Vec<Vec<f32>>,
    /// Sum of every float output of the last call: a cheap fingerprint of the whole state chain.
    pub last_checksum: f64,
}

impl Run {
    /// Median call time; the first call (warm-up) is left out when there are others.
    pub fn median_ms(&self) -> f64 {
        percentile(self.steady(), 0.5)
    }

    pub fn p95_ms(&self) -> f64 {
        percentile(self.steady(), 0.95)
    }

    /// Time per call over the audio each call covers: under 1 keeps up with live audio.
    pub fn real_time_factor(&self, m: &ModelManifest) -> f64 {
        self.median_ms() / m.shift_ms()
    }

    fn steady(&self) -> &[f64] {
        if self.call_ms.len() > 1 { &self.call_ms[1..] } else { &self.call_ms }
    }
}

fn percentile(xs: &[f64], q: f64) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Streams `calls` windows through `backend` from zero states, as the listener's `step` does.
pub fn stream(backend: &mut dyn InferenceBackend, m: &ModelManifest, calls: usize, keep: usize) -> Result<Run, BackendError> {
    let mut states: Vec<(String, Tensor)> =
        m.states.iter().map(|s| (s.name.clone(), Tensor::zeros(s.dtype, &s.shape))).collect();
    let mut features = Features::new(1);
    let mut run = Run { call_ms: Vec::with_capacity(calls), log_probs: Vec::new(), last_checksum: 0.0 };
    for i in 0..calls {
        let mut feeds = Vec::with_capacity(states.len() + 1);
        feeds.push(("x".to_owned(), features.window(m)));
        feeds.append(&mut states);
        let start = Instant::now();
        let mut out = backend.run(feeds)?;
        run.call_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        for s in &m.states {
            let t = out.remove(&format!("new_{}", s.name)).ok_or_else(|| format!("no output new_{}", s.name))?;
            states.push((s.name.clone(), t));
        }
        if i < keep {
            let lp = out.get("log_probs").and_then(Tensor::f32).ok_or("no float output log_probs")?;
            run.log_probs.push(lp.to_vec());
        }
        if i + 1 == calls {
            let outputs = out.values().chain(states.iter().map(|(_, t)| t));
            run.last_checksum = outputs.filter_map(Tensor::f32).flatten().map(|&x| f64::from(x)).sum();
        }
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::Features;

    #[test]
    fn features_are_deterministic_and_in_range() {
        let mut a = Features::new(1);
        let first: Vec<f32> = (0..3).map(|_| a.next_value()).collect();
        let mut b = Features::new(1);
        assert_eq!(first, (0..3).map(|_| b.next_value()).collect::<Vec<_>>());
        assert!(first.iter().all(|v| (-15.0..5.0).contains(v)));
    }
}
