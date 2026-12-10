//! `checker.ts`: Pronunciation Mode (`measureDurations`, `judgePronunciation`).

use indexmap::{IndexMap, IndexSet};

use super::*;
use crate::engine::duration::{DurationKind, DurationRatio, DurationSite};
use crate::engine::pronunciation::{score_articulatory_site, score_duration_slip, score_phoneme_slip, ArticulatoryHead, PronunciationJudgment, PronunciationState, SlipInput};

impl Checker {
    fn aux_digit(s: &str, i: i64) -> Option<u8> {
        if i < 0 { None } else { s.as_bytes().get(i as usize).copied() }
    }

    /// Queue the aligned phones' duration sites; measure those whose right context has landed.
    pub(crate) fn measure_durations(&mut self) -> Vec<DurationRatio> {
        if self.durations.is_none() || !self.heads.has_timing() || self.index.aux.gem.is_empty() {
            return vec![];
        }
        let mut sites: Vec<DurationSite> = Vec::new();
        {
            let aux = &self.index.aux;
            for s in &self.steps {
                let Step::Diag { ref_, obs } = *s else { continue };
                if self.rc(ref_) != self.obs_p(obs) || obs + 1 >= self.obs.len() as i64 {
                    continue;
                }
                let mut next_obs = obs + 1;
                while (next_obs as usize) < self.obs.len() && (self.obs[next_obs as usize].p == '|' || self.obs[next_obs as usize].junk) {
                    next_obs += 1;
                }
                if next_obs as usize >= self.obs.len() {
                    continue;
                }
                let p = self.ref_[ref_ as usize];
                let Some(token) = self.token(p) else { continue };
                let from = 2 * self.obs[obs as usize].start;
                let to = 2 * self.obs[next_obs as usize].start;
                let madd = Self::aux_digit(&aux.madd, ref_);
                let kind = if "aiu".contains(p) && madd == Some(b'0') {
                    Some(DurationKind::Short)
                } else if "AIU".contains(p) && madd != Some(b'0') {
                    Some(DurationKind::Madd)
                } else if Self::aux_digit(&aux.gem, ref_) == Some(b'1') {
                    Some(DurationKind::Gem)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    let madd_class = if kind == DurationKind::Madd { Some(madd.map_or(f64::NAN, |d| (d - b'0') as f64) as i64) } else { None };
                    sites.push(DurationSite { kind, ref_, token, from, to, madd_class });
                }
            }
        }
        let d = self.durations.as_mut().unwrap();
        for s in sites {
            d.add(s);
        }
        d.flush(&self.heads)
    }

    /// Whether this site was already judged (or its word has a memorization issue); records it as judged.
    fn pron_first(&mut self, wi: i64, key: &str) -> Option<String> {
        let key = format!("{}:{}", self.occurrence, key);
        if self.judged_sites.contains(&key) || self.open.contains_key(&wi) || self.decided.contains(&wi) {
            return None;
        }
        self.judged_sites.insert(key.clone());
        Some(key)
    }

    fn pron_report(&mut self, out: &mut Vec<CheckerEvent>, wi: i64, j: Option<PronunciationJudgment>) {
        let Some(j) = j else { return };
        let cfg = self.pronunciation_cfg.as_ref().unwrap();
        if let Some(allowed) = &cfg.classes {
            if !allowed.contains(&j.error_class) {
                return;
            }
        }
        self.seq += 1;
        let w = &self.index.words[wi as usize];
        let e = CheckerEvent {
            v: EVENT_SCHEMA_VERSION,
            id: format!("{}:{}:{}#{}", w.surah, w.ayah, w.word, self.seq),
            time_ms: self.now_ms,
            state: match j.state {
                PronunciationState::Confirmed => CheckerState::Confirmed,
                PronunciationState::Uncertain => CheckerState::Uncertain,
            },
            error_class: ErrorClass::from(j.error_class),
            location: self.to_ref(wi),
            expected: Some(j.expected.clone().unwrap_or_else(|| self.ref_str(self.w_start(wi), self.w_end(wi)))),
            observed: j.observed.clone(),
            confidence: j.confidence,
            occurrence: if self.occurrences_on { Some(self.occurrence) } else { None },
            due: None,
        };
        self.emitted.push(e.clone());
        out.push(e);
    }

    /// Pronunciation Mode: judge the aligned words without a memorization issue, once each, after their right context
    /// landed. Duration sites come from `measured`; slips and tajweed sites from the window's latest alignment.
    pub(crate) fn judge_pronunciation(&mut self, out: &mut Vec<CheckerEvent>, measured: &[DurationRatio], final_: bool) {
        let cfg = self.pronunciation_cfg.clone().unwrap();
        for r in measured {
            let wi = self.word_at(r.ref_);
            if let Some(_key) = self.pron_first(wi, &format!("d{}@{}", r.ref_, r.from)) {
                let conf = self.heads.stats(r.from >> 1, (r.to + 1) >> 1).conf_mean;
                let j = score_duration_slip(r, conf, &cfg);
                self.pron_report(out, wi, j);
            }
        }
        // A word is read once every phone of it was heard, with no insertion or deletion inside it.
        let mut heard_at: IndexMap<i64, Vec<i64>> = IndexMap::new();
        let mut broken: IndexSet<i64> = IndexSet::new();
        let mut reached: i64 = -1;
        for s in &self.steps {
            match *s {
                Step::Diag { ref_, obs } => {
                    heard_at.entry(self.word_at(ref_)).or_default().push(obs);
                    reached = reached.max(ref_);
                }
                Step::Del { ref_ } => {
                    broken.insert(self.word_at(ref_));
                }
                Step::Ins { at, .. } => {
                    if at < self.ref_.len() as i64 && self.w_start(self.word_at(at)) < at {
                        broken.insert(self.word_at(at));
                    }
                }
                _ => {}
            }
        }
        for (wi, at) in &heard_at {
            let wi = *wi;
            let expected = self.word_chars(wi);
            let heard: Vec<char> = at.iter().map(|&k| self.obs[k as usize].p).collect();
            let Some(frames) = &self.frames else { continue };
            if heard == expected || broken.contains(&wi) || at.len() != expected.len() || !(final_ || reached >= self.w_end(wi)) {
                continue;
            }
            let f0 = self.obs[at[0] as usize].start;
            let last = *at.last().unwrap();
            let f1 = match self.obs.get(last as usize + 1) {
                Some(n) => n.start,
                None => self.obs[last as usize].end + 1,
            };
            if f0 < frames.start_frame() || f1 > frames.end_frame() {
                continue;
            }
            let (fs, fe) = (frames.start_frame(), frames.end_frame());
            let _ = (fs, fe);
            if self.pron_first(wi, &format!("w{wi}")).is_none() {
                continue;
            }
            let ids_e = self.ids(&expected);
            let ids_h = self.ids(&heard);
            let e = self.heads.inter1_nll(&ids_e, f0, f1);
            let h = self.heads.inter1_nll(&ids_h, f0, f1);
            let conf = self.heads.stats(f0, f1).conf_mean.unwrap_or_else(|| at.iter().fold(0.0, |a, &k| a + self.obs[k as usize].conf) / at.len() as f64);
            let frames = self.frames.as_ref().unwrap();
            let expected_s: String = expected.iter().collect();
            let heard_s: String = heard.iter().collect();
            let j = score_phoneme_slip(
                &SlipInput {
                    expected: &expected_s,
                    heard: &heard_s,
                    conf: Some(conf),
                    llr_final: frames.nll(&ids_e, f0, f1, None, None) - frames.nll(&ids_h, f0, f1, None, None),
                    llr_inter1: match (e, h) {
                        (Some(e), Some(h)) => Some(e - h),
                        _ => None,
                    },
                },
                &cfg,
            );
            self.pron_report(out, wi, j);
        }
        if !self.heads.has_articulatory() || self.index.aux.gem.is_empty() {
            return;
        }
        // Same right context as the delayed durations: a site is scored once 200 ms past its end has landed.
        let edge = if final_ { f64::INFINITY } else { (self.heads.aux_end - 10) as f64 };
        let steps = self.steps.clone();
        for s in &steps {
            let Step::Diag { ref_, obs } = *s else { continue };
            if self.rc(ref_) != self.obs_p(obs) || obs + 1 >= self.obs.len() as i64 {
                continue;
            }
            let mut next_obs = obs + 1;
            while (next_obs as usize) < self.obs.len() && (self.obs[next_obs as usize].p == '|' || self.obs[next_obs as usize].junk) {
                next_obs += 1;
            }
            if next_obs as usize >= self.obs.len() {
                continue;
            }
            let from = 2 * self.obs[obs as usize].start;
            let to = 2 * self.obs[next_obs as usize].start;
            if to as f64 > edge {
                continue;
            }
            for (name, head) in [("tafkheem", ArticulatoryHead::Tafkheem), ("ghunna", ArticulatoryHead::Ghunna), ("qalqalah", ArticulatoryHead::Qalqalah)] {
                let digits = match head {
                    ArticulatoryHead::Tafkheem => &self.index.aux.tafkheem,
                    ArticulatoryHead::Ghunna => &self.index.aux.ghunna,
                    ArticulatoryHead::Qalqalah => &self.index.aux.qalqalah,
                };
                let label = Self::aux_digit(digits, ref_).map_or(0, |d| (d - b'0') as usize);
                if label != 0 {
                    let wi = self.word_at(ref_);
                    if self.pron_first(wi, &format!("{name}{ref_}")).is_some() {
                        let j = score_articulatory_site(&self.heads, head, label, from, to, &cfg);
                        self.pron_report(out, wi, j);
                    }
                }
            }
        }
    }
}
