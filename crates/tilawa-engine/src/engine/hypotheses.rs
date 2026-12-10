//! Upstream `src/engine/hypotheses.ts`: the tracker's competing hypotheses across ambiguous phrases.

use std::cmp::Ordering;

use crate::js;

/// Top-K competing tracker hypotheses across ambiguous (mutashabihat) phrases. Each global assessment's fitting
/// candidates are matched to the retained hypotheses by overlapping word ranges; a hypothesis that stops being
/// listed for `dropAfter` assessments is dropped. One resolves early once it has led every retained competitor for
/// `resolveAfter` assessments in a row, its lead never shrinking, at least `minLeadShare` of the commit margin, while
/// its words kept extending and the runner-up's did not: the continuation picked it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HypothesisOptions {
    /// Hypotheses retained. Default 3.
    pub k: Option<usize>,
    /// Consecutive assessments the leader must hold. Default 2.
    pub resolve_after: Option<usize>,
    /// Share of the separation margin the leader's lead must reach. Default 0.5.
    pub min_lead_share: Option<f64>,
    /// Assessments a hypothesis may go unlisted before it is dropped. Default 2.
    pub drop_after: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HypothesisCandidate {
    pub first_word: usize,
    pub last_word: usize,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hypothesis {
    pub first_word: usize,
    pub last_word: usize,
    pub score: f64,
    /// Consecutive assessments this one was the leader.
    pub led: usize,
    /// Lead over the runner-up at each of those assessments.
    pub leads: Vec<f64>,
    pub missed: usize,
    /// Its last word advanced at the latest assessment.
    pub extended: bool,
}

/// What `update` returns upstream: `{ resolved }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HypothesisUpdate {
    pub resolved: bool,
}

#[derive(Debug, Clone)]
pub struct Hypotheses {
    list: Vec<Hypothesis>,
    k: usize,
    resolve_after: usize,
    min_lead_share: f64,
    drop_after: usize,
}

impl Hypotheses {
    pub fn new(o: HypothesisOptions) -> Self {
        Hypotheses {
            list: Vec::new(),
            k: o.k.unwrap_or(3),
            resolve_after: o.resolve_after.unwrap_or(2),
            min_lead_share: o.min_lead_share.unwrap_or(0.5),
            drop_after: o.drop_after.unwrap_or(2),
        }
    }

    pub fn retained(&self) -> &[Hypothesis] {
        &self.list
    }

    pub fn reset(&mut self) {
        self.list = Vec::new();
    }

    /// One assessment: `pool` ranked best (lowest score) first, distinct locations. Returns whether the leader resolved
    /// the ambiguity given the commit margin `required`.
    pub fn update(&mut self, pool: &[HypothesisCandidate], required: f64) -> HypothesisUpdate {
        let top = &pool[..pool.len().min(self.k)];
        // Indices into `list` of the hypotheses matched at this assessment (upstream's `seen` set).
        let mut seen: Vec<usize> = Vec::new();
        for c in top {
            let found = self.list.iter().enumerate().position(|(i, x)| !seen.contains(&i) && x.first_word <= c.last_word && c.first_word <= x.last_word);
            if let Some(i) = found {
                let h = &mut self.list[i];
                h.extended = c.last_word > h.last_word;
                h.first_word = c.first_word;
                h.last_word = c.last_word;
                h.score = c.score;
                h.missed = 0;
                seen.push(i);
            } else {
                self.list.push(Hypothesis { first_word: c.first_word, last_word: c.last_word, score: c.score, led: 0, leads: Vec::new(), missed: 0, extended: true });
                seen.push(self.list.len() - 1);
            }
        }
        for (i, h) in self.list.iter_mut().enumerate() {
            if !seen.contains(&i) {
                h.missed += 1;
                h.extended = false;
            }
        }
        // Listed hypotheses rank first: an unlisted one's score is stale, it no longer fits.
        let drop_after = self.drop_after;
        self.list.retain(|h| h.missed < drop_after);
        // Stable, as `Array.prototype.sort` is.
        self.list.sort_by(|a, b| {
            let by_missed = (a.missed > 0).cmp(&(b.missed > 0));
            if by_missed != Ordering::Equal { by_missed } else { js::cmp_f64(a.score, b.score) }
        });
        self.list.truncate(self.k);
        if self.list.is_empty() || self.list[0].missed > 0 {
            return HypothesisUpdate { resolved: false };
        }
        let has_runner = self.list.len() > 1;
        let lead = if has_runner && self.list[1].missed == 0 { self.list[1].score - self.list[0].score } else { f64::INFINITY };
        for h in self.list.iter_mut().skip(1) {
            h.led = 0;
            h.leads = Vec::new();
        }
        let leader = &mut self.list[0];
        if lead > 0.0 {
            leader.led += 1;
            leader.leads.push(lead);
        } else {
            leader.led = 0;
            leader.leads = Vec::new();
        }
        let steady = leader.leads.iter().enumerate().all(|(i, &v)| i == 0 || v >= leader.leads[i - 1]);
        let runner_extended = has_runner && self.list[1].extended;
        let leader = &self.list[0];
        let resolved = has_runner && leader.led >= self.resolve_after && steady && lead >= self.min_lead_share * required && leader.extended && !runner_extended;
        HypothesisUpdate { resolved }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(first: usize, last: usize, score: f64) -> HypothesisCandidate {
        HypothesisCandidate { first_word: first, last_word: last, score }
    }

    #[test]
    fn a_steady_extending_leader_resolves() {
        let mut h = Hypotheses::new(HypothesisOptions::default());
        assert!(!h.update(&[cand(0, 4, 1.0), cand(100, 104, 5.0)], 2.0).resolved);
        // The leader's words advance, the runner-up's do not; its lead holds.
        assert!(h.update(&[cand(0, 5, 1.0), cand(100, 104, 5.0)], 2.0).resolved);
        assert_eq!(h.retained().len(), 2);
        h.reset();
        assert!(h.retained().is_empty());
    }

    #[test]
    fn unlisted_hypotheses_are_dropped_after_drop_after() {
        let mut h = Hypotheses::new(HypothesisOptions::default());
        h.update(&[cand(0, 4, 1.0), cand(100, 104, 5.0)], 2.0);
        h.update(&[cand(0, 5, 1.0)], 2.0);
        assert_eq!(h.retained().len(), 2);
        h.update(&[cand(0, 6, 1.0)], 2.0);
        assert_eq!(h.retained().len(), 1);
    }
}
