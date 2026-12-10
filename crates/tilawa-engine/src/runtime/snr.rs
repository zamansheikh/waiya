//! Upstream `src/runtime/snr.ts`: local SNR per fbank frame, from the log-mel energies the listener already computes.
//! The noise floor follows the quietest recent energy (it drops at once and rises at most `riseDb` per 10 ms frame), so
//! pauses between words re-anchor it; SNR is the frame's energy above that floor, in dB.

use crate::js;

const DB: f64 = 10.0 / std::f64::consts::LN_10;

#[derive(Debug, Clone)]
pub struct SnrEstimator {
    floor: f64,
    rise_db: f64,
    max_db: f64,
}

impl Default for SnrEstimator {
    fn default() -> Self {
        Self::new(0.02, 60.0)
    }
}

impl SnrEstimator {
    pub fn new(rise_db: f64, max_db: f64) -> Self {
        Self { floor: f64::INFINITY, rise_db, max_db }
    }

    /// One fbank frame (natural-log mel energies); returns its SNR in dB.
    pub fn push(&mut self, log_mel: &[f32]) -> f64 {
        let mut m = f64::NEG_INFINITY;
        for &x in log_mel {
            m = js::max(m, f64::from(x));
        }
        let mut s = 0.0;
        for &x in log_mel {
            s += (f64::from(x) - m).exp();
        }
        let db = DB * (m + (s / log_mel.len() as f64).ln());
        self.floor = js::min(db, self.floor + self.rise_db);
        js::min(self.max_db, js::max(0.0, db - self.floor))
    }
}
