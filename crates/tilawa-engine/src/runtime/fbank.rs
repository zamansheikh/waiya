//! Upstream `src/runtime/fbank.ts`: streaming 80-dim log-mel fbank at 16 kHz, identical to the student's training
//! features: `torchaudio.compliance.kaldi.fbank(w, num_mel_bins=80, dither=0, energy_floor=1e-10, high_freq=-400)` on
//! float samples in [-1, 1]: 25 ms povey window, 10 ms shift, snip_edges, per-frame DC removal, pre-emphasis 0.97.

use std::f64::consts::PI;
use std::sync::LazyLock;

use crate::js;

pub const SAMPLE_RATE: u32 = 16000;
const WIN: usize = 400;
const HOP: usize = 160;
const NFFT: usize = 512;
const MELS: usize = 80;
const EPS: f64 = 1.1920928955078125e-7;

fn mel(hz: f64) -> f64 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

static POVEY: LazyLock<Vec<f64>> =
    LazyLock::new(|| (0..WIN).map(|i| (0.5 - 0.5 * ((2.0 * PI * i as f64) / (WIN as f64 - 1.0)).cos()).powf(0.85)).collect());

/// One triangular filter: its first bin and its weights.
#[derive(Debug, Clone)]
struct MelFilter {
    start: usize,
    weights: Vec<f64>,
}

fn make_mel_bank(high_frequency: f64) -> Vec<MelFilter> {
    let lo = mel(20.0);
    let hi = mel(high_frequency);
    let step = (hi - lo) / (MELS as f64 + 1.0);
    (0..MELS)
        .map(|m| {
            let m = m as f64;
            let (l, c, r) = (lo + m * step, lo + (m + 1.0) * step, lo + (m + 2.0) * step);
            let mut bins = Vec::new();
            let mut weights = Vec::new();
            for k in 0..NFFT / 2 {
                let f = mel((k as f64 * f64::from(SAMPLE_RATE)) / NFFT as f64);
                let v = js::min((f - l) / (c - l), (r - f) / (r - c));
                if v > 0.0 {
                    bins.push(k);
                    weights.push(v);
                }
            }
            MelFilter { start: bins.first().copied().unwrap_or(0), weights }
        })
        .collect()
}

static MEL_BANK: LazyLock<Vec<MelFilter>> = LazyLock::new(|| make_mel_bank(f64::from(SAMPLE_RATE) / 2.0 - 400.0));
static COS: LazyLock<Vec<f64>> = LazyLock::new(|| (0..NFFT / 2).map(|k| ((-2.0 * PI * k as f64) / NFFT as f64).cos()).collect());
static SIN: LazyLock<Vec<f64>> = LazyLock::new(|| (0..NFFT / 2).map(|k| ((-2.0 * PI * k as f64) / NFFT as f64).sin()).collect());
static REVERSED: LazyLock<Vec<usize>> = LazyLock::new(|| {
    (0..NFFT)
        .map(|i| {
            let (mut r, mut b, mut x) = (0, 1, i);
            while b < NFFT {
                r = (r << 1) | (x & 1);
                b <<= 1;
                x >>= 1;
            }
            r
        })
        .collect()
});

/// In-place radix-2 FFT. Only bins 0 to NFFT / 2 - 1 are read afterwards (the mel bank's), so the last stage leaves
/// the upper half as it was. Every value read is computed exactly as the textbook loop computes it, butterfly for
/// butterfly; only the loop order (each twiddle read once a stage) and the twiddle 1 + 0i (k = 0, a plain sum and
/// difference: the same numbers, a zero's sign aside, which the power spectrum squares away) and the real input's zero
/// imaginary parts in the first two stages are cheaper. `im` must be all +0 on the way in (a real input).
fn fft(re: &mut [f64; NFFT], im: &mut [f64; NFFT]) {
    let (cos, sin, reversed) = (&*COS, &*SIN, &*REVERSED);
    for i in 0..NFFT {
        let j = reversed[i];
        if i < j {
            re.swap(i, j);
        }
    }
    // The input is real: the imaginary parts are +0 and stay +0 through the first stage (sums and differences of +0),
    // and the second stage's odd twiddle (k = 1) multiplies a real value.
    let mut a = 0;
    while a < NFFT {
        let xr = re[a + 1];
        re[a + 1] = re[a] - xr;
        re[a] += xr;
        a += 2;
    }
    {
        let wr = cos[NFFT / 4];
        let wi = sin[NFFT / 4];
        let mut a = 0;
        while a < NFFT {
            let b = a + 2;
            let xr = re[b];
            re[b] = re[a] - xr;
            re[a] += xr;
            let (c, e) = (a + 1, a + 3);
            let yr = re[e] * wr;
            let yi = re[e] * wi;
            re[e] = re[c] - yr;
            im[e] = -yi;
            re[c] += yr;
            im[c] = yi;
            a += 4;
        }
    }
    let mut len = 8;
    while len < NFFT {
        let half = len >> 1;
        let stride = NFFT / len;
        let mut a = 0;
        while a < NFFT {
            let b = a + half;
            let xr = re[b];
            let xi = im[b];
            re[b] = re[a] - xr;
            im[b] = im[a] - xi;
            re[a] += xr;
            im[a] += xi;
            a += len;
        }
        for k in 1..half {
            let wr = cos[k * stride];
            let wi = sin[k * stride];
            let mut a = k;
            while a < NFFT {
                let b = a + half;
                let xr = re[b] * wr - im[b] * wi;
                let xi = re[b] * wi + im[b] * wr;
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
                a += len;
            }
        }
        len <<= 1;
    }
    // The last stage (len = NFFT): one butterfly per bin, whose lower output alone is read.
    let half = NFFT >> 1;
    re[0] += re[half];
    im[0] += im[half];
    for a in 1..half {
        let b = a + half;
        let wr = cos[a];
        let wi = sin[a];
        re[a] += re[b] * wr - im[b] * wi;
        im[a] += re[b] * wi + im[b] * wr;
    }
}

/// Upstream `Fbank`.
#[derive(Debug, Clone)]
pub struct Fbank {
    /// The bank's weights end to end, and each filter's first and last-plus-one bin: one array read a weight.
    starts: Vec<usize>,
    ends: Vec<usize>,
    weights: Vec<f64>,
    pending: Vec<f32>,
    re: Box<[f64; NFFT]>,
    im: Box<[f64; NFFT]>,
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Fbank {
    pub fn new(high_frequency: Option<f64>) -> Self {
        let custom;
        let bank: &[MelFilter] = match high_frequency {
            None => &MEL_BANK,
            Some(hf) => {
                custom = make_mel_bank(hf);
                &custom
            }
        };
        Self {
            starts: bank.iter().map(|b| b.start).collect(),
            ends: bank.iter().map(|b| b.start + b.weights.len()).collect(),
            weights: bank.iter().flat_map(|b| b.weights.iter().copied()).collect(),
            pending: Vec::new(),
            re: Box::new([0.0; NFFT]),
            im: Box::new([0.0; NFFT]),
        }
    }

    /// Accepts 16 kHz float samples in [-1, 1]; returns every newly complete frame.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        let mut buf = Vec::with_capacity(self.pending.len() + samples.len());
        buf.extend_from_slice(&self.pending);
        buf.extend_from_slice(samples);
        let povey = &*POVEY;
        let mut out = Vec::new();
        let mut off = 0;
        while off + WIN <= buf.len() {
            // Samples 0 to WIN - 1 are written below; the rest of the FFT's input is zero.
            self.re[WIN..].fill(0.0);
            self.im.fill(0.0);
            let mut mean = 0.0;
            for i in 0..WIN {
                mean += f64::from(buf[off + i]);
            }
            mean /= WIN as f64;
            // Each centred sample once, as the one before the next (the first is its own).
            let mut prev = f64::from(buf[off]) - mean;
            for i in 0..WIN {
                let x = f64::from(buf[off + i]) - mean;
                self.re[i] = (x - 0.97 * prev) * povey[i];
                prev = x;
            }
            fft(&mut self.re, &mut self.im);
            let mut frame = vec![0f32; MELS];
            let mut w = 0;
            for (m, out_m) in frame.iter_mut().enumerate() {
                let mut e = 0.0;
                for k in self.starts[m]..self.ends[m] {
                    e += self.weights[w] * (self.re[k] * self.re[k] + self.im[k] * self.im[k]);
                    w += 1;
                }
                *out_m = js::max(e, EPS).ln() as f32;
            }
            out.push(frame);
            off += HOP;
        }
        self.pending = buf[off..].to_vec();
        out
    }
}
