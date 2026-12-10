//! Upstream `src/runtime/audio.ts`: the streaming resampler, and the energy VAD the web microphone uses.

use crate::js;

/// Upstream `Resampler`: streaming windowed-sinc resampler, low-passed just under the output Nyquist.
#[derive(Debug, Clone)]
pub struct Resampler {
    pub from: u32,
    pub to: u32,
    ratio: f64,
    cutoff: f64,
    history: Vec<f32>,
    /// Input position of the next output sample, relative to `history[0]`.
    pos: f64,
}

const TAPS: f64 = 16.0;

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let (f, t) = (f64::from(from), f64::from(to));
        Self { from, to, ratio: f / t, cutoff: js::min(1.0, t / f) * 0.95, history: Vec::new(), pos: 0.0 }
    }

    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        if self.from == self.to {
            return input.to_vec();
        }
        let mut buf = Vec::with_capacity(self.history.len() + input.len());
        buf.extend_from_slice(&self.history);
        buf.extend_from_slice(input);
        let taps = (TAPS / self.cutoff).ceil();
        let len = buf.len() as f64;
        let mut out = Vec::new();
        while self.pos + taps < len {
            let c = self.pos.floor();
            let mut s = 0.0;
            let mut norm = 0.0;
            let mut k = c - taps + 1.0;
            while k <= c + taps {
                let x = (k - self.pos) * self.cutoff;
                let w = 0.5 + 0.5 * ((std::f64::consts::PI * (k - self.pos)) / (taps + 1.0)).cos();
                let h = (if x == 0.0 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) }) * w;
                norm += h;
                if k >= 0.0 {
                    s += f64::from(buf[k as usize]) * h;
                }
                k += 1.0;
            }
            out.push((s / norm) as f32);
            self.pos += self.ratio;
        }
        let keep = js::max(0.0, self.pos.floor() - taps);
        self.history = buf[keep as usize..].to_vec();
        self.pos -= keep;
        out
    }

    /// The samples still held back for the filter's right side.
    pub fn flush(&mut self) -> Vec<f32> {
        let taps = (TAPS / self.cutoff).ceil();
        if self.from == self.to { Vec::new() } else { self.push(&vec![0.0; taps as usize + 1]) }
    }
}

/// Upstream `VadOptions`.
#[derive(Debug, Clone, Copy, Default)]
pub struct VadOptions {
    /// Speech starts above this RMS level in dBFS once the noise floor is learnt; default 12 dB above the floor.
    pub margin_db: Option<f64>,
    /// Keep this much audio after speech ends before closing, and this much before it starts.
    pub hang_ms: Option<f64>,
    pub pre_roll_ms: Option<f64>,
}

/// Upstream `Vad`: energy VAD with an adaptive noise floor, on 16 kHz audio in 20 ms frames. It gates what reaches the
/// listener, so the model doesn't run on long silences. Dropped audio compresses the session's timeline, so the
/// hangover must outlast the checker's confirm delay (2.5 s by default): pending errors confirm on the blanks decoded
/// during the hangover.
#[derive(Debug, Clone)]
pub struct Vad {
    floor_db: f64,
    speaking: bool,
    silent_ms: f64,
    pre: Vec<Vec<f32>>,
    rest: Vec<f32>,
    margin: f64,
    hang: f64,
    pre_roll: f64,
}

const VAD_FRAME: usize = 320;

impl Vad {
    pub fn new(options: VadOptions) -> Self {
        Self {
            floor_db: -60.0,
            speaking: false,
            silent_ms: 0.0,
            pre: Vec::new(),
            rest: Vec::new(),
            margin: options.margin_db.unwrap_or(12.0),
            hang: options.hang_ms.unwrap_or(4000.0),
            pre_roll: options.pre_roll_ms.unwrap_or(300.0),
        }
    }

    pub fn active(&self) -> bool {
        self.speaking
    }

    /// Returns the audio to pass on: speech plus pre-roll and hangover, in order.
    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut buf = Vec::with_capacity(self.rest.len() + samples.len());
        buf.extend_from_slice(&self.rest);
        buf.extend_from_slice(samples);
        let mut out: Vec<f32> = Vec::new();
        let mut off = 0;
        while off + VAD_FRAME <= buf.len() {
            let f = &buf[off..off + VAD_FRAME];
            let mut e = 0.0;
            for &x in f {
                e += f64::from(x) * f64::from(x);
            }
            let db = 10.0 * (e / f.len() as f64 + 1e-12).log10();
            let loud = db > self.floor_db + self.margin;
            if !loud {
                self.floor_db += (db - self.floor_db) * if db < self.floor_db { 0.2 } else { 0.01 };
            }
            if loud {
                if !self.speaking {
                    for p in self.pre.drain(..) {
                        out.extend(p);
                    }
                }
                self.pre.clear();
                self.speaking = true;
                self.silent_ms = 0.0;
            } else if self.speaking {
                self.silent_ms += 20.0;
                if self.silent_ms > self.hang {
                    self.speaking = false;
                }
            }
            if self.speaking {
                out.extend_from_slice(f);
            } else {
                self.pre.push(f.to_vec());
                if self.pre.len() as f64 * 20.0 > self.pre_roll {
                    self.pre.remove(0);
                }
            }
            off += VAD_FRAME;
        }
        self.rest = buf[off..].to_vec();
        out
    }
}
