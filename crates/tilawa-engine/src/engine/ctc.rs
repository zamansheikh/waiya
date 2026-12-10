//! Upstream `src/engine/ctc.ts`: top-k posterior rows as per-frame log-probabilities, and the CTC forward sum.
//!
//! `PosteriorFrames::row` hands out `Arc<[f64]>` (upstream's `Float64Array`), cached per frame behind a `RefCell`, so
//! every query method takes `&self` as upstream's methods can be called while a row is held. Frames are `i64`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use super::evidence::{EvidenceError, TopKPosteriors};

/// Floor for any token's probability, so log-scores stay finite. See docs/evidence-contract.md.
const MIN_P: f64 = 1e-6;

/// Top-k posterior rows accumulated across a session, expanded on demand into per-frame log-probabilities over the
/// blank (id 0) and the inventory tokens (ids 1..size).
#[derive(Debug)]
pub struct PosteriorFrames {
    size: usize,
    boundary_id: Option<usize>,
    ids: Vec<usize>,
    probs: Vec<f64>,
    k: usize,
    start: i64,
    cache: RefCell<HashMap<i64, Arc<[f64]>>>,
    /// `nll` of a plain chain (no repeats, no cut) by labels and frame range. A row never changes once appended, so the
    /// same question has the same answer while its first frame is kept; the checker asks the same ones at every cell
    /// while a phrase stays in its window.
    chains: RefCell<HashMap<String, (i64, f64)>>,
}

impl PosteriorFrames {
    /// `boundary_id`: a word-boundary token (`ref-v3` `|`) whose probability is merged into blank, exactly, in every
    /// row. Label sequences never carry it, so its mass is timing, not identity. Omitted, rows are unchanged.
    pub fn new(size: usize, boundary_id: Option<usize>) -> Self {
        PosteriorFrames { size, boundary_id, ids: Vec::new(), probs: Vec::new(), k: 0, start: -1, cache: RefCell::default(), chains: RefCell::default() }
    }

    pub fn start_frame(&self) -> i64 {
        self.start
    }

    pub fn end_frame(&self) -> i64 {
        self.start + (self.ids.len() / self.k.max(1)) as i64
    }

    pub fn append(&mut self, p: &TopKPosteriors) -> Result<(), EvidenceError> {
        let expected = p.n_frames * p.k as i64;
        if p.ids.len() as i64 != expected || p.probs.len() as i64 != expected {
            return Err(EvidenceError(format!(
                "Posterior rows hold {} ids and {} probs, expected nFrames x k = {}",
                p.ids.len(),
                p.probs.len(),
                expected
            )));
        }
        if self.k != 0 && p.k != self.k {
            return Err(EvidenceError(format!("Posterior k changed from {} to {} within a session", self.k, p.k)));
        }
        if self.start != -1 && p.start_frame != self.end_frame() {
            return Err(EvidenceError(format!(
                "Posterior rows start at frame {}, expected {} to continue the session",
                p.start_frame,
                self.end_frame()
            )));
        }
        for &id in &p.ids {
            if id > self.size {
                return Err(EvidenceError(format!("Posterior token id {} is outside the inventory's 0..{}", id, self.size)));
            }
        }
        if self.start == -1 {
            self.start = p.start_frame;
        }
        self.k = p.k;
        self.ids.extend_from_slice(&p.ids);
        self.probs.extend_from_slice(&p.probs);
        Ok(())
    }

    /// Forget rows before `frame`.
    pub fn drop_before(&mut self, frame: i64) {
        let rows = (self.ids.len() / self.k.max(1)) as i64;
        let drop = rows.min(frame - self.start);
        if drop <= 0 {
            return;
        }
        let n = drop as usize * self.k;
        self.ids.drain(..n);
        self.probs.drain(..n);
        self.start += drop;
        let start = self.start;
        self.cache.get_mut().retain(|&f, _| f >= start);
        self.chains.get_mut().retain(|_, chain| chain.0 >= start);
    }

    /// Whether token `id` is among the listed top-k at `frame`.
    pub fn lists(&self, frame: i64, id: usize) -> bool {
        let r = (frame - self.start) * self.k as i64;
        for c in 0..self.k as i64 {
            let at = r + c;
            if at >= 0 && (at as usize) < self.ids.len() && self.ids[at as usize] == id {
                return true;
            }
        }
        false
    }

    /// Log-probabilities of blank and every token at `frame`; omitted mass is spread over the unlisted tokens.
    pub fn row(&self, frame: i64) -> Arc<[f64]> {
        if let Some(row) = self.cache.borrow().get(&frame) {
            return row.clone();
        }
        let r = (frame - self.start) * self.k as i64;
        let row: Arc<[f64]> = if r < 0 || (r as usize) + self.k > self.ids.len() {
            // Upstream reads `undefined` ids here and every entry comes out NaN.
            vec![f64::NAN; self.size + 1].into()
        } else {
            let r = r as usize;
            let mut p = vec![0.0f64; self.size + 1];
            let mut listed = 0.0;
            let mut unlisted = self.size + 1;
            for c in 0..self.k {
                let id = self.ids[r + c];
                if p[id] == 0.0 {
                    unlisted -= 1;
                }
                p[id] += self.probs[r + c];
                listed += self.probs[r + c];
            }
            let rest = if unlisted > 0 { crate::js::max(0.0, 1.0 - listed) / unlisted as f64 } else { 0.0 };
            let mut total = 0.0;
            for v in p.iter_mut() {
                if *v == 0.0 {
                    *v = rest;
                }
                total += *v;
            }
            if let Some(b) = self.boundary_id {
                if b > 0 && b <= self.size {
                    p[0] += p[b];
                    p[b] = 0.0;
                }
            }
            p.iter().map(|&v| crate::js::max(MIN_P, v / total).ln()).collect::<Vec<f64>>().into()
        };
        self.cache.borrow_mut().insert(frame, row.clone());
        row
    }

    /// CTC negative log-likelihood, in nats, of `labels` (token ids, no blanks) over frames `[from, to)`.
    /// `repeats` are inclusive label spans that may be said again: from the end of the span, the forward
    /// sum may re-enter its first label. The same arcs the alignment already uses to repeat a contiguous
    /// word or ayah. No filler loop. Omitted, the sum is the plain chain.
    /// `cut`, when present, removes those frames from both the emissions and the
    /// recurrence; it does not replace them with blank or modify stored evidence.
    pub fn nll(&self, labels: &[usize], from: i64, to: i64, repeats: Option<&[(i64, i64)]>, cut: Option<(i64, i64)>) -> f64 {
        if repeats.is_some() || cut.is_some() || from < self.start {
            return ctc_nll(|f| self.row(f), labels, from, to, repeats, cut);
        }
        let joined: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
        let key = format!("{} {} {}", from, to, joined.join(","));
        if let Some(known) = self.chains.borrow().get(&key) {
            return known.1;
        }
        let nll = ctc_nll(|f| self.row(f), labels, from, to, None, None);
        // A bound on what is kept, far above a window's questions; forgetting only means asking again.
        let mut chains = self.chains.borrow_mut();
        if chains.len() >= 4096 {
            chains.clear();
        }
        chains.insert(key, (from, nll));
        nll
    }
}

/// CTC negative log-likelihood of `labels` over frames `[from, to)` of any log-probability rows (blank at 0). The sum
/// [`PosteriorFrames::nll`] runs, shared with the dense multi-head rows. `row_at` may return any `AsRef<[f64]>`
/// (`Arc<[f64]>`, `Vec<f64>`, `&[f64]`).
pub fn ctc_nll<R: AsRef<[f64]>>(
    mut row_at: impl FnMut(i64) -> R,
    labels: &[usize],
    mut from: i64,
    to: i64,
    repeats: Option<&[(i64, i64)]>,
    cut: Option<(i64, i64)>,
) -> f64 {
    let l = labels.len();
    // Excise frames, rather than forcing them to blank. The state distribution carries directly
    // across the cut, exactly as it would on the concatenated remaining rows.
    if let Some(c) = cut {
        if from >= c.0 && from < c.1 {
            from = c.1;
        }
    }
    if to <= from {
        return if l > 0 { f64::INFINITY } else { 0.0 };
    }
    let s_count = 2 * l + 1;
    // Each state's token and whether it may skip the blank before it, once.
    let mut token = vec![0usize; s_count];
    let mut skips = vec![false; s_count];
    let mut s = 1;
    while s < s_count {
        token[s] = labels[(s - 1) >> 1];
        s += 2;
    }
    let mut s = 3;
    while s < s_count {
        skips[s] = token[s] != token[s - 2];
        s += 2;
    }
    let back = repeat_back(repeats, l);
    let mut prev = vec![f64::NEG_INFINITY; s_count];
    let mut next = vec![0.0f64; s_count];
    let r0 = row_at(from);
    let r0 = r0.as_ref();
    prev[0] = r0[0];
    if l > 0 {
        prev[1] = r0[token[1]];
    }
    for f in (from + 1)..to {
        if let Some(c) = cut {
            if f >= c.0 && f < c.1 {
                continue;
            }
        }
        let row = row_at(f);
        let row = row.as_ref();
        next[0] = prev[0] + row[0];
        for s in 1..s_count {
            let mut a = log_add(prev[s], prev[s - 1]);
            if skips[s] {
                a = log_add(a, prev[s - 2]);
            }
            if let Some(back) = &back {
                if (s & 1) == 1 {
                    let extra = &back[(s - 1) >> 1];
                    for &e in extra {
                        a = log_add(a, prev[e]);
                    }
                }
            }
            next[s] = a + row[token[s]];
        }
        std::mem::swap(&mut prev, &mut next);
    }
    let end = if l > 0 { log_add(prev[s_count - 1], prev[s_count - 2]) } else { prev[0] };
    -end
}

/// States that may re-enter each label, for contiguous repeat arcs. `None` when there are none.
fn repeat_back(repeats: Option<&[(i64, i64)]>, l: usize) -> Option<Vec<Vec<usize>>> {
    let repeats = repeats?;
    if repeats.is_empty() || l == 0 {
        return None;
    }
    let s_count = 2 * l + 1;
    let mut lists: Vec<Vec<usize>> = vec![Vec::new(); l];
    let mut any = false;
    for &(start, end) in repeats {
        if start < 0 || end < start || end >= l as i64 {
            continue;
        }
        let (start, end) = (start as usize, end as usize);
        for state in [2 * end + 1, 2 * end + 2] {
            if state >= s_count || state == 2 * start + 1 || lists[start].contains(&state) {
                continue;
            }
            lists[start].push(state);
            any = true;
        }
    }
    if any { Some(lists) } else { None }
}

pub fn log_add(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        return b;
    }
    if b == f64::NEG_INFINITY {
        return a;
    }
    if a > b { a + (b - a).exp().ln_1p() } else { b + (a - b).exp().ln_1p() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_add_matches_the_direct_sum() {
        let got = log_add(0.2f64.ln(), 0.3f64.ln());
        assert!((got - 0.5f64.ln()).abs() < 1e-12);
        assert_eq!(log_add(f64::NEG_INFINITY, -1.0), -1.0);
    }

    #[test]
    fn nll_of_a_certain_chain_is_zero() {
        // One label over two frames: blank-free rows, both frames certain of token 1.
        let mut pf = PosteriorFrames::new(2, None);
        pf.append(&TopKPosteriors { k: 1, start_frame: 0, n_frames: 2, ids: vec![1, 1], probs: vec![1.0, 1.0] }).unwrap();
        let v = pf.nll(&[1], 0, 2, None, None);
        assert!(v.abs() < 1e-5, "{v}");
        assert_eq!(pf.nll(&[1, 2], 0, 1, None, None), f64::INFINITY);
        assert_eq!(pf.nll(&[], 0, 0, None, None), 0.0);
    }

    #[test]
    fn append_checks_continuity() {
        let mut pf = PosteriorFrames::new(2, None);
        pf.append(&TopKPosteriors { k: 1, start_frame: 5, n_frames: 1, ids: vec![1], probs: vec![1.0] }).unwrap();
        assert_eq!(pf.end_frame(), 6);
        assert!(pf.append(&TopKPosteriors { k: 1, start_frame: 9, n_frames: 1, ids: vec![1], probs: vec![1.0] }).is_err());
        assert!(pf.append(&TopKPosteriors { k: 1, start_frame: 6, n_frames: 1, ids: vec![7], probs: vec![1.0] }).is_err());
    }
}
