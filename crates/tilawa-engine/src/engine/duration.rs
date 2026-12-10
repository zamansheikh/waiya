//! Upstream `src/engine/duration.ts`: speaker-rate-normalized duration ratios from the 20 ms `timing_log_probs` and
//! `gem` heads. A site is measured only once `rightContext` frames past its end have landed, never at the causal edge,
//! and its duration is divided by the speaker's running median short-vowel duration: a madd of ratio ~2 is two harakat
//! for this reciter at this pace.
//!
//! Deviation: upstream's `DelayedDurations` holds the live `HeadFrames`; the Rust one takes `&HeadFrames` in
//! [`DelayedDurations::flush`] instead, so the owner of the heads keeps mutating them.

use std::collections::HashSet;

use indexmap::IndexMap;

use super::multihead::HeadFrames;
use crate::js;

#[derive(Debug, Clone, Default)]
pub struct DurationConfig {
    /// 20 ms frames of evidence past a site's end before it is measured. Default 10 (200 ms).
    pub right_context: Option<i64>,
    /// Most recent short vowels the median runs over. Default 64.
    pub window: Option<usize>,
    /// Short vowels measured before any ratio is reported. Default 5.
    pub min_vowels: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationKind {
    Short,
    Madd,
    Gem,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DurationSite {
    pub kind: DurationKind,
    /// Reference phoneme offset the site measures (upstream `ref`).
    pub ref_: i64,
    /// CTC id of its token.
    pub token: usize,
    /// Half-open 20 ms frame range the token may occupy: from its onset to the next phone's onset.
    pub from: i64,
    pub to: i64,
    /// `ref-v3` aux madd class (`aux_schema.madd`), for madd sites.
    pub madd_class: Option<i64>,
}

/// `DurationSite` plus what was measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DurationRatio {
    pub kind: DurationKind,
    pub ref_: i64,
    pub token: usize,
    pub from: i64,
    pub to: i64,
    pub madd_class: Option<i64>,
    /// Expected occupied 20 ms frames: the timing head's probability mass on the token over the range.
    pub frames: f64,
    /// `frames` over the running median short-vowel frames at measuring time.
    pub ratio: f64,
    /// Mean P(geminated) over the range, for `gem` sites with the head present.
    pub gem_prob: Option<f64>,
}

/// Running median over the latest `window` values.
#[derive(Debug, Clone)]
pub struct RunningMedian {
    values: Vec<f64>,
    window: usize,
}

impl Default for RunningMedian {
    fn default() -> Self {
        RunningMedian::new(64)
    }
}

impl RunningMedian {
    pub fn new(window: usize) -> Self {
        RunningMedian { values: Vec::new(), window }
    }

    pub fn count(&self) -> usize {
        self.values.len()
    }

    pub fn push(&mut self, v: f64) {
        if !v.is_finite() || v <= 0.0 {
            return;
        }
        self.values.push(v);
        if self.values.len() > self.window {
            self.values.remove(0);
        }
    }

    pub fn median(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        let mut s = self.values.clone();
        s.sort_by(|a, b| js::cmp_f64(*a, *b));
        let m = s.len() >> 1;
        Some(if s.len() % 2 == 1 { s[m] } else { (s[m - 1] + s[m]) / 2.0 })
    }
}

/// Soft occupancy: sum over `[from, to)` of the timing head's probability of `token`; `None` if a row is missing.
pub fn occupancy(heads: &HeadFrames, token: usize, from: i64, to: i64) -> Option<f64> {
    let mut n = 0.0;
    let mut f = from;
    while f < to {
        let row = heads.timing_row(f)?;
        // `row[token]` past the row is `undefined` upstream: exp(NaN) = NaN.
        n += row.get(token).copied().unwrap_or(f64::NAN).exp();
        f += 1;
    }
    Some(n)
}

/// Spoken 20 ms span inside `[from, to)` using `speech_state`: counts frames from `from` until `to` or a silence run
/// of 2+ consecutive frames (`P(silence) >= 0.6`). Real CTC timing heads emit 1-2 frame spikes regardless of how long a
/// vowel is held, so measuring spoken inter-onset span gives true harakat ratios without counting trailing pauses.
/// Upstream's `silenceThreshold` default is 0.6.
pub fn spoken_span(heads: &HeadFrames, from: i64, to: i64, silence_threshold: Option<f64>) -> Option<f64> {
    let silence_threshold = silence_threshold.unwrap_or(0.6);
    let mut spoken = 0.0;
    let mut silent_run = 0;
    let mut f = from;
    while f < to {
        let ss = heads.speech_state_at(f)?;
        if f64::from(ss[0]) >= silence_threshold {
            silent_run += 1;
            if silent_run >= 2 {
                break;
            }
        } else {
            if silent_run == 1 {
                spoken += 1.0;
            }
            silent_run = 0;
            spoken += 1.0;
        }
        f += 1;
    }
    Some(spoken)
}

#[derive(Debug)]
pub struct DelayedDurations {
    pending: IndexMap<(i64, i64), DurationSite>,
    done: HashSet<(i64, i64)>,
    rate: RunningMedian,
    results: Vec<DurationRatio>,
    right_context: i64,
    min_vowels: usize,
}

impl DelayedDurations {
    pub fn new(cfg: &DurationConfig) -> Self {
        DelayedDurations {
            pending: IndexMap::new(),
            done: HashSet::new(),
            rate: RunningMedian::new(cfg.window.unwrap_or(64)),
            results: Vec::new(),
            right_context: cfg.right_context.unwrap_or(10),
            min_vowels: cfg.min_vowels.unwrap_or(5),
        }
    }

    /// Queue a site; the same reference phoneme at the same onset is queued once.
    pub fn add(&mut self, site: DurationSite) {
        let key = (site.ref_, site.from);
        if self.done.contains(&key) || self.pending.contains_key(&key) || site.to <= site.from {
            return;
        }
        self.pending.insert(key, site);
    }

    /// Median short vowel, in 20 ms frames, so far.
    pub fn median(&self) -> Option<f64> {
        if self.rate.count() >= self.min_vowels { self.rate.median() } else { None }
    }

    /// Measure every site whose right context has landed, oldest first. Short vowels update the rate before later sites.
    pub fn flush(&mut self, heads: &HeadFrames) -> Vec<DurationRatio> {
        let edge = heads.aux_end - self.right_context;
        let mut ready: Vec<((i64, i64), DurationSite)> =
            self.pending.iter().filter(|(_, s)| s.to <= edge).map(|(k, s)| (*k, *s)).collect();
        ready.sort_by_key(|(_, s)| s.from);
        let mut out: Vec<DurationRatio> = Vec::new();
        for (key, s) in ready {
            self.pending.shift_remove(&key);
            self.done.insert(key);
            let frames = if heads.has_speech_state() {
                spoken_span(heads, s.from, s.to, None)
            } else {
                occupancy(heads, s.token, s.from, s.to)
            };
            let Some(frames) = frames else { continue };
            if frames <= 0.0 {
                continue;
            }
            if s.kind == DurationKind::Short {
                self.rate.push(frames);
                continue;
            }
            let Some(median) = self.median() else { continue };
            let mut r = DurationRatio {
                kind: s.kind,
                ref_: s.ref_,
                token: s.token,
                from: s.from,
                to: s.to,
                madd_class: s.madd_class,
                frames,
                ratio: frames / median,
                gem_prob: None,
            };
            if s.kind == DurationKind::Gem {
                let mut n = 0usize;
                let mut sum = 0.0;
                let mut peak = 0.0;
                let mut f = s.from;
                while f < s.to {
                    if let Some(ss) = heads.speech_state_at(f) {
                        if f64::from(ss[0]) >= 0.6 && n > 0 {
                            break;
                        }
                    }
                    if let Some(g) = heads.gem_at(f) {
                        n += 1;
                        sum += g;
                        if g > peak {
                            peak = g;
                        }
                    }
                    f += 1;
                }
                if n > 0 {
                    r.gem_prob = Some(if heads.has_speech_state() { peak } else { sum / n as f64 });
                }
            }
            out.push(r);
            self.results.push(r);
        }
        out
    }

    pub fn all(&self) -> &[DurationRatio] {
        &self.results
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_windows_and_ignores_bad_values() {
        let mut m = RunningMedian::new(4);
        m.push(f64::NAN);
        m.push(-1.0);
        assert_eq!(m.median(), None);
        for v in [1.0, 5.0, 3.0, 4.0] {
            m.push(v);
        }
        assert_eq!(m.count(), 4);
        assert_eq!(m.median(), Some(3.5));
        m.push(10.0);
        assert_eq!(m.count(), 4);
        assert_eq!(m.median(), Some(4.5));
    }

    #[test]
    fn add_ignores_empty_and_repeated_sites() {
        let mut d = DelayedDurations::new(&DurationConfig::default());
        let s = DurationSite { kind: DurationKind::Madd, ref_: 3, token: 1, from: 5, to: 9, madd_class: Some(1) };
        d.add(s);
        d.add(s);
        d.add(DurationSite { to: 5, ref_: 4, ..s });
        assert_eq!(d.pending.len(), 1);
        let heads = HeadFrames::new(None);
        assert!(d.flush(&heads).is_empty());
    }
}
