//! `checker.ts`: the alignment of the window's phonemes onto the reference and the small scorers built on it
//! (`labelledPause`, `measureMadd`, `align`, `markPhrases`, `chargeAlign`, `wrong`, `scoreGap`, `edgeFit`, `resplit`,
//! `wordSteps`, `fitSpan`, `suffixUnspoken`, `continuationFit`, `insertionFit`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexSet;

use super::*;
use crate::engine::fuzzy::{align_substring, deletion_cost, insertion_cost, sub_cost, AlignOptions};
use crate::engine::gap_decode::min_gap_frames;
use crate::engine::madd_drops::{is_madd_letter, stem_consonant};
use crate::engine::tracker::{insertion_drop_fit, issue_drop_fit, IssueDropFit, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE, MISFIT_MAX_COST};

#[derive(Debug, Clone)]
pub(crate) struct MaddHit {
    pub word: i64,
    pub frame: i64,
    pub span: i64,
    pub cons_obs: i64,
    pub hamza_obs: i64,
    pub pause: bool,
    /// A madd letter of the written word was heard between the consonant and the hamza.
    pub matched: bool,
}

pub(crate) struct FitSpan {
    pub cost: f64,
    /// `{ refAt, obs }` pairs.
    pub matches: Vec<(i64, i64)>,
}

impl Checker {
    /// The same silence the inner-waqf path labels: a blank of `GAP_PAD_S` between two phones.
    pub(crate) fn labelled_pause(&self, prev: i64) -> bool {
        if self.frame_ms <= 0.0 || prev < 0 || prev + 1 >= self.obs.len() as i64 {
            return false;
        }
        let mut a = self.obs[prev as usize].end + 1;
        let b = self.obs[prev as usize + 1].start;
        if let Some(frames) = &self.frames {
            if frames.start_frame() >= 0 && a >= frames.start_frame() && b <= frames.end_frame() {
                if let Some(id) = self.token(self.obs[prev as usize].p) {
                    while a < b {
                        let row = frames.row(a);
                        let mut best = 0usize;
                        for i in 1..row.len() {
                            if row[i] > row[best] {
                                best = i;
                            }
                        }
                        if best != id {
                            break;
                        }
                        a += 1;
                    }
                }
            }
        }
        if b - a < min_gap_frames(self.frame_ms) {
            return false;
        }
        match &self.frames {
            Some(frames) if frames.start_frame() >= 0 && a >= frames.start_frame() && b <= frames.end_frame() => {
                let owns = 0.5f64.ln();
                for f in a..b {
                    if frames.row(f)[0] < owns {
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    }

    /// Connected madds the alignment has both edges for. A pause between the words is not one of them.
    pub(crate) fn measure_madd(&self, aligned: &[Step]) -> Vec<MaddHit> {
        let mut exact: HashMap<i64, i64> = HashMap::new();
        let mut seen: IndexSet<i64> = IndexSet::new();
        for s in aligned {
            if let Step::Diag { ref_, obs } = *s {
                if self.rc(ref_) == Some(self.obs[obs as usize].p) {
                    exact.insert(ref_, obs);
                    seen.insert(self.word_at(ref_));
                }
            }
        }
        let mut out = Vec::new();
        for &wi in &seen {
            let Some(&next) = self.madd.munfasil.get(&(wi as usize)) else { continue };
            let next = next as i64;
            let cons = stem_consonant(&self.ref_, self.w_start(wi), self.w_end(wi));
            let hamza = self.w_start(next);
            let cons_obs = exact.get(&cons).copied();
            let hamza_obs = exact.get(&hamza).copied();
            let (Some(cons_obs), Some(hamza_obs)) = (cons_obs, hamza_obs) else { continue };
            if cons < self.w_start(wi) || hamza_obs <= cons_obs {
                continue;
            }
            let span = self.obs[hamza_obs as usize].start - self.obs[cons_obs as usize].start;
            if span <= 0 {
                continue;
            }
            let mut pause = false;
            let mut k = cons_obs;
            while k < hamza_obs && !pause {
                pause = self.labelled_pause(k);
                k += 1;
            }
            let mut matched = false;
            if !pause {
                for s in aligned {
                    let Step::Diag { ref_, obs } = *s else { continue };
                    if obs <= cons_obs || obs >= hamza_obs {
                        continue;
                    }
                    if ref_ < self.w_start(wi) || ref_ >= self.w_end(wi) {
                        continue;
                    }
                    if self.rc(ref_) == Some(self.obs[obs as usize].p) && is_madd_letter(self.ref_[ref_ as usize]) {
                        matched = true;
                    }
                }
            }
            out.push(MaddHit { word: wi, frame: self.obs[cons_obs as usize].start, span, cons_obs, hamza_obs, pause, matched });
        }
        out
    }

    /// Vowel-drop candidates shorter than every earlier matched madd in this session. A matched madd that is not
    /// that short joins the baseline; a flagged drop does not, so one miss cannot lower the bar for the next.
    pub(crate) fn madd_now(&self, aligned: &[Step]) -> (Vec<MaddHit>, Vec<PastMadd>) {
        let mut hits = self.measure_madd(aligned);
        hits.sort_by_key(|h| h.frame);
        let mut baseline: Vec<PastMadd> = self.past_madd.clone();
        let mut flags: Vec<MaddHit> = Vec::new();
        for m in hits {
            let mut min = f64::INFINITY;
            let mut any = false;
            for b in baseline.iter().filter(|b| b.frame < m.frame) {
                any = true;
                min = js::min(min, b.span as f64);
            }
            if self.madd.drops.contains_key(&(m.word as usize)) && !m.pause && any && (m.span as f64) < min {
                flags.push(m);
            } else if m.matched && !m.pause && !baseline.iter().any(|b| b.frame == m.frame) {
                baseline.push(PastMadd { frame: m.frame, span: m.span });
            }
        }
        (flags, baseline)
    }

    /// Per-window cost tables: every cell cost depends only on the window position and the heard phoneme.
    fn costs_for(&mut self, p: char) -> Arc<RowCosts> {
        if let Some(c) = self.row_costs.get(&p) {
            return c.clone();
        }
        let n = (self.hi - self.lo) as usize;
        let mut sub = vec![0.0; n];
        let mut ins = vec![0.0; n + 1];
        for i in 0..n {
            sub[i] = sub_cost(self.ref_[self.lo as usize + i], p);
        }
        for i in 0..=n {
            ins[i] = insertion_cost(&self.ref_, self.lo as usize + i, p, Some(self.hi as usize));
        }
        let c = Arc::new(RowCosts { sub, ins });
        self.row_costs.insert(p, c.clone());
        c
    }

    /// Weighted alignment of the window's phonemes from the anchor, with jump arcs to every word start in the window.
    pub(crate) fn align(&mut self) -> Vec<Step> {
        if self.lo != self.cost_lo || self.hi != self.cost_hi {
            self.cost_lo = self.lo;
            self.cost_hi = self.hi;
            self.row_costs.clear();
            let n = (self.hi - self.lo) as usize;
            let mut del = vec![0.0; n];
            for i in 0..n {
                let at = self.lo + i as i64;
                // The listener can shorten any doubled sound, including a shadda, without dropping the word.
                let c = self.rc(at);
                del[i] = if c == self.rc(at - 1) || c == self.rc(at + 1) { HELD } else { deletion_cost(&self.ref_, at as usize) };
            }
            self.del_cost = del;
        }
        let lo = self.lo;
        let a0 = (self.w_start(self.anchor.unwrap()) - lo) as usize;
        let n = (self.hi - self.lo) as usize;
        let m = self.obs.len();
        let w = n + 1;
        // Row j of the table depends only on the window (lo, hi), the anchor, `lead` and the heard phonemes up to j.
        // Upstream keeps the previous call's rows and computes only the rows after the unchanged prefix; the values
        // are the same as a full fill, which is what this does.
        let mut d = vec![0.0f64; (m + 1) * w];
        let mut op = vec![OP_START; (m + 1) * w];
        let mut jump_from = vec![0usize; m + 1];
        let mut starts: Vec<usize> = Vec::new();
        let mut between = vec![false; n + 1];
        for i in 0..=n {
            if self.word_starts.contains(&(lo + i as i64)) {
                starts.push(i);
                between[i] = true;
            }
        }
        between[n] = true;
        let jumps = |d: &mut Vec<f64>, op: &mut Vec<u8>, jump_from: &mut Vec<usize>, j: usize| {
            let row = j * w;
            let mut k = 0usize;
            let mut low = d[row];
            for i in 1..=n {
                let v = d[row + i];
                if v < low {
                    low = v;
                    k = i;
                }
            }
            jump_from[j] = k;
            let via = low + JUMP;
            for &s in &starts {
                let at = row + s;
                if via < d[at] {
                    d[at] = via;
                    op[at] = OP_JUMP;
                }
            }
        };
        for x in d.iter_mut().take(w) {
            *x = f64::INFINITY;
        }
        d[a0] = 0.0;
        op[a0] = OP_START;
        for i in a0 + 1..=n {
            d[i] = d[i - 1] + self.del_cost[i - 1];
            op[i] = OP_DEL;
        }
        jumps(&mut d, &mut op, &mut jump_from, 0);
        let costs: Vec<Arc<RowCosts>> = (0..m).map(|j| self.costs_for(self.obs[j].p)).collect();
        for j in 1..=m {
            let p = self.obs[j - 1].p;
            let c = &costs[j - 1];
            let (sub, ins_cost) = (&c.sub, &c.ins);
            // A repeated decoded sound can be lengthening even at a word edge, where the reference has no matching
            // run. Use the same held-sound charge as judging; keep ordinary insertion costs for unrelated speech.
            let noise = if j >= 2 && p == self.obs[j - 2].p { HELD } else { UNIT };
            let row = j * w;
            let prev = row - w;
            let junk = self.obs[j - 1].junk;
            let lead_at: i64 = if (j as i64) <= self.lead { a0 as i64 } else { -1 };
            // Column 0: no diagonal or deletion into it.
            {
                let extra = if junk && between[0] {
                    PHRASE
                } else if lead_at == 0 {
                    LEAD
                } else if ins_cost[0] < noise {
                    ins_cost[0]
                } else {
                    noise
                };
                let ins = d[prev] + extra;
                d[row] = if ins < f64::INFINITY { ins } else { f64::INFINITY };
                op[row] = if ins < f64::INFINITY && lead_at == 0 { OP_LEAD } else { OP_INS };
            }
            let mut left = d[row];
            for i in 1..=n {
                let mut best = d[prev + i - 1] + sub[i - 1];
                let mut o = OP_DIAG;
                let extra = if junk && between[i] {
                    PHRASE
                } else if i as i64 == lead_at {
                    LEAD
                } else {
                    let c = ins_cost[i];
                    if c < noise { c } else { noise }
                };
                let ins = d[prev + i] + extra;
                if ins < best {
                    best = ins;
                    o = if i as i64 == lead_at { OP_LEAD } else { OP_INS };
                }
                let del = left + self.del_cost[i - 1];
                if del < best {
                    best = del;
                    o = OP_DEL;
                }
                d[row + i] = best;
                op[row + i] = o;
                left = best;
            }
            jumps(&mut d, &mut op, &mut jump_from, j);
        }

        let mut i = 0usize;
        for k in 1..=n {
            if d[m * w + k] < d[m * w + i] {
                i = k;
            }
        }
        let mut steps: Vec<Step> = Vec::new();
        let mut j = m;
        loop {
            let o = op[j * w + i];
            if o == OP_START {
                break;
            }
            if o == OP_INS {
                j -= 1;
                steps.push(Step::Ins { at: lo + i as i64, obs: j as i64 });
            } else if o == OP_LEAD {
                j -= 1;
                steps.push(Step::Lead { obs: j as i64 });
            } else if o == OP_DIAG {
                i -= 1;
                j -= 1;
                steps.push(Step::Diag { ref_: lo + i as i64, obs: j as i64 });
            } else if o == OP_DEL {
                i -= 1;
                steps.push(Step::Del { ref_: lo + i as i64 });
            } else {
                steps.push(Step::Jump);
                i = jump_from[j];
            }
        }
        steps.reverse();
        steps
    }

    /// Mark phrases that end at each phoneme from `from` on: the alignment consumes them for `PHRASE`. Once anchored, a
    /// run the window's own text fits at least as well is that text (ءَامِنِينَ, not آمين).
    pub(crate) fn mark_phrases(&mut self, from: i64) {
        let mut end = from + 1;
        while end <= self.obs.len() as i64 {
            for pi in 0..self.phrases.len() {
                let p = &self.phrases[pi];
                let start = js::max(0.0, end as f64 - (p.len() as f64 * 1.6).ceil() - 4.0) as i64;
                let tail: Vec<char> = self.obs[start as usize..end as usize].iter().map(|x| x.p).collect();
                let a = align_substring(&tail, 0, tail.len(), p, |_| true, &AlignOptions::default());
                let Some(a) = a else { continue };
                if (a.end as i64) < tail.len() as i64 - 1 || a.cost / UNIT / p.len() as f64 > PHRASE_MAX_COST {
                    continue;
                }
                if self.anchor.is_some() {
                    let text = align_substring(&self.ref_, self.lo as usize, self.hi as usize, &tail[a.start..], |_| true, &AlignOptions::default());
                    if let Some(text) = text {
                        if text.cost <= a.cost {
                            continue;
                        }
                    }
                }
                for k in (start as usize + a.start)..end as usize {
                    self.obs[k].junk = true;
                }
            }
            end += 1;
        }
    }

    pub(crate) fn charge(v: &mut Visit, cost: f64) {
        v.cost += cost;
        if cost >= UNIT {
            v.hard += 1.0;
        }
    }
    pub(crate) fn sub_charge(r: char, p: char) -> f64 {
        if r == p {
            0.0
        } else if is_cons(r) && is_cons(p) {
            sub_cost(r, p)
        } else {
            SOFT
        }
    }
    pub(crate) fn del_charge(&self, at: i64) -> f64 {
        let c = self.rc(at);
        if c == self.rc(at - 1) || c == self.rc(at + 1) {
            HELD
        } else if c.is_some_and(is_cons) {
            UNIT
        } else {
            SOFT
        }
    }
    /// Inserting `p` before `ref[at]`, after the heard `prev`.
    pub(crate) fn ins_charge(&self, at: i64, p: char, prev: Option<char>) -> f64 {
        if Some(p) == self.rc(at - 1) || Some(p) == self.rc(at) || Some(p) == prev {
            HELD
        } else if is_cons(p) {
            UNIT
        } else {
            SOFT
        }
    }

    /// `obs[i]?.p` (`None` for an index outside the window).
    pub(crate) fn obs_p(&self, i: i64) -> Option<char> {
        if i < 0 { None } else { self.obs.get(i as usize).map(|h| h.p) }
    }

    /// Min-charge alignment of `obs[from, to)` onto word `wi`. The path is that alignment.
    pub(crate) fn charge_align(&self, wi: i64, from: i64, to: i64) -> Vec<Step> {
        let start = self.w_start(wi);
        let n = (self.w_end(wi) - start) as usize;
        let m = js::max(0.0, (to - from) as f64) as usize;
        let ww = m + 1;
        let mut cost = vec![0.0f64; (n + 1) * ww];
        let mut back = vec![0usize; (n + 1) * ww];
        let mut kind = vec![0u8; (n + 1) * ww];
        for j in 1..=m {
            cost[j] = cost[j - 1] + self.ins_charge(start, self.obs[(from + j as i64 - 1) as usize].p, self.obs_p(from + j as i64 - 2));
            back[j] = j - 1;
            kind[j] = OP_INS;
        }
        for i in 1..=n {
            let at = start + i as i64 - 1;
            let del = self.del_charge(at);
            let row = i * ww;
            let above = row - ww;
            cost[row] = cost[above] + del;
            back[row] = above;
            kind[row] = OP_DEL;
            for j in 1..=m {
                let p = self.obs[(from + j as i64 - 1) as usize].p;
                let sub = Self::sub_charge(self.ref_[at as usize], p);
                let mut best = cost[above + j - 1] + sub;
                let mut b = above + j - 1;
                let mut k = OP_DIAG;
                let dcost = cost[above + j] + del;
                if dcost < best {
                    best = dcost;
                    b = above + j;
                    k = OP_DEL;
                }
                let icost = cost[row + j - 1] + self.ins_charge(at + 1, p, self.obs_p(from + j as i64 - 2));
                if icost < best {
                    best = icost;
                    b = row + j - 1;
                    k = OP_INS;
                }
                cost[row + j] = best;
                back[row + j] = b;
                kind[row + j] = k;
            }
        }
        let mut path: Vec<Step> = Vec::new();
        let mut cell = n * ww + m;
        while cell > 0 {
            let i = (cell / ww) as i64;
            let j = (cell % ww) as i64;
            let how = kind[cell];
            if how == OP_DIAG {
                path.push(Step::Diag { ref_: start + i - 1, obs: from + j - 1 });
            } else if how == OP_DEL {
                path.push(Step::Del { ref_: start + i - 1 });
            } else {
                path.push(Step::Ins { at: start + i, obs: from + j - 1 });
            }
            cell = back[cell];
        }
        path.reverse();
        path
    }

    /// Whether a visit's cost makes the words `[v.word, last]` it covers a wrong word rather than a mispronounced one.
    pub(crate) fn wrong(&self, v: &Visit, last: Option<i64>) -> bool {
        let last = last.unwrap_or(v.word);
        let mut weight = 0.0;
        let mut consonants: i64 = 0;
        let mut k = self.w_start(v.word);
        while k < self.w_end(last) {
            let hard = is_cons(self.ref_[k as usize]);
            weight += if hard { UNIT } else { SOFT };
            if hard {
                consonants += 1;
            }
            k += 1;
        }
        let length = (self.w_end(last) - self.w_start(v.word)) as f64;
        v.cost / ((weight * v.covered as f64) / length) > WRONG && v.hard >= js::max(1.0, js::min(MIN_HARD as f64, consonants as f64))
    }

    pub(crate) fn skeleton(&self, wi: i64) -> String {
        self.word_chars(wi).into_iter().filter(|&p| is_cons(p)).collect()
    }
    pub(crate) fn has_consonant(&self, wi: i64) -> bool {
        self.word_chars(wi).into_iter().any(is_cons)
    }

    /// Score phonemes heard where the alignment skipped words `[from, to]`, as one visit over them.
    pub(crate) fn score_gap(&self, from: i64, to: i64, said: &[Heard]) -> Visit {
        let start = self.w_start(from);
        let end = self.w_end(to);
        let mut v = Visit { word: from, covered: end - start, consumed: said.len() as i64, cost: 0.0, hard: 0.0, kept: 0, obs_from: 0, obs_to: 0, step_from: None, step_to: None };
        let said_chars: Vec<char> = said.iter().map(|p| p.p).collect();
        let a = align_substring(&self.ref_, start as usize, end as usize, &said_chars, |o| o as i64 == start, &AlignOptions { conf: None, strict_start: true });
        let Some(a) = a else {
            v.cost = f64::INFINITY;
            v.hard = f64::INFINITY;
            return v;
        };
        let mut at = start;
        for o in &a.path {
            match *o {
                crate::engine::align::AlignmentOp::Ins { obs, obs_at } => {
                    let prev = if obs_at >= 1 { said.get(obs_at - 1).map(|p| p.p) } else { None };
                    Self::charge(&mut v, self.ins_charge(at, obs, prev));
                }
                crate::engine::align::AlignmentOp::Del { ref_at, .. } => {
                    at = a.start as i64 + ref_at as i64 + 1;
                    Self::charge(&mut v, self.del_charge(at - 1));
                }
                crate::engine::align::AlignmentOp::Sub { ref_, obs, ref_at, .. } => {
                    at = a.start as i64 + ref_at as i64 + 1;
                    Self::charge(&mut v, Self::sub_charge(ref_, obs));
                }
                crate::engine::align::AlignmentOp::Match { ref_, ref_at, .. } => {
                    at = a.start as i64 + ref_at as i64 + 1;
                    Self::charge(&mut v, Self::sub_charge(ref_, ref_));
                }
            }
        }
        let mut k = a.end as i64;
        while k < end {
            Self::charge(&mut v, self.del_charge(k));
            k += 1;
        }
        v
    }

    /// Costs of word `wi` read from its far edge (its start when `after`, else its end) against the first `j` of `heard`,
    /// read the same way, for every `j`.
    pub(crate) fn edge_fit(&self, wi: i64, heard: &[char], after: bool, noise: bool) -> Vec<f64> {
        let ws = self.w_start(wi);
        let we = self.w_end(wi);
        let n = (we - ws) as usize;
        let r = |i: i64| if after { ws + i } else { we - 1 - i };
        let pos = |i: i64| if after { ws + i } else { we - i };
        let ins = |i: usize, j: usize| {
            let cost = insertion_cost(&self.ref_, pos(i as i64) as usize, heard[j - 1], Some(we as usize));
            if noise {
                js::min(cost, if j >= 2 && heard[j - 1] == heard[j - 2] { HELD } else { UNIT })
            } else {
                cost
            }
        };
        let del = |i: usize| {
            let at = r(i as i64);
            if noise && (self.rc(at) == self.rc(at - 1) || self.rc(at) == self.rc(at + 1)) {
                HELD
            } else {
                deletion_cost(&self.ref_, at as usize)
            }
        };
        let hl = heard.len();
        let mut row = vec![0.0f64; hl + 1];
        for j in 1..=hl {
            row[j] = row[j - 1] + ins(0, j);
        }
        for i in 1..=n {
            let mut next = vec![0.0f64; hl + 1];
            next[0] = row[0] + del(i - 1);
            for j in 1..=hl {
                let a = row[j - 1] + sub_cost(self.ref_[r(i as i64 - 1) as usize], heard[j - 1]);
                let b = row[j] + del(i - 1);
                let c = next[j - 1] + ins(i, j);
                next[j] = js::min(js::min(a, b), c);
            }
            row = next;
        }
        row
    }

    /// An added word found inside a word can take the word's edge with it: وبنين كريم aligned as وبنِ[ينكر]يم, held
    /// sounds being cheap to insert beside the word's own. Unless the word fits worse on its own, split the visit's
    /// heard phonemes again where it fits best, the added word keeping the rest on its side: it was said between the
    /// words.
    pub(crate) fn resplit(&self, issue: &mut Issue, v: &Visit, after: bool) {
        if v.obs_from < 0 {
            return;
        }
        let mut at: Vec<i64> = Vec::new();
        for k in v.obs_from..v.obs_to {
            if !self.obs[k as usize].junk {
                at.push(k);
            }
        }
        if !after {
            at.reverse();
        }
        let heard: Vec<char> = at.iter().map(|&k| self.obs[k as usize].p).collect();
        let keep: Vec<char> = at.iter().filter(|&&k| k < issue.obs_from || k >= issue.obs_to).map(|&k| self.obs[k as usize].p).collect();
        let now = self.edge_fit(v.word, &keep, after, false)[keep.len()];
        let fit = self.edge_fit(v.word, &heard, after, false);
        let mut best: i64 = -1;
        let mut s: usize = 0;
        while s + MIN_ADDED as usize + 1 <= heard.len() {
            if heard[s..].iter().filter(|&&p| is_cons(p)).count() >= 2 && (best < 0 || fit[s] < fit[best as usize]) {
                best = s as i64;
            }
            s += 1;
        }
        if best < 0 || fit[best as usize] > now {
            return;
        }
        let mut rest: Vec<i64> = at[best as usize..].to_vec();
        rest.sort();
        issue.obs_from = rest[0];
        issue.obs_to = *rest.last().unwrap() + 1;
        issue.observed = Some(rest.iter().map(|&k| self.obs[k as usize].p).collect());
    }

    /// Rebuild a whole-word fit after choosing an insertion between two intact neighboring words.
    pub(crate) fn word_steps(&self, wi: i64, from: i64, to: i64) -> Vec<Step> {
        let ws = self.w_start(wi);
        let we = self.w_end(wi);
        let n = (we - ws) as usize;
        let m = (to - from) as usize;
        let width = m + 1;
        let mut d = vec![0.0f64; (n + 1) * width];
        let mut op = vec![0u8; d.len()];
        let ins = |at: i64, j: usize| {
            let p = self.obs[(from + j as i64 - 1) as usize].p;
            js::min(insertion_cost(&self.ref_, at as usize, p, Some(we as usize)), if Some(p) == self.obs_p(from + j as i64 - 2) { HELD } else { UNIT })
        };
        let del = |at: i64| if self.rc(at) == self.rc(at - 1) || self.rc(at) == self.rc(at + 1) { HELD } else { deletion_cost(&self.ref_, at as usize) };
        for j in 1..=m {
            d[j] = d[j - 1] + ins(ws, j);
            op[j] = OP_INS;
        }
        for i in 1..=n {
            let row = i * width;
            let prev = row - width;
            let at = ws + i as i64 - 1;
            d[row] = d[prev] + del(at);
            op[row] = OP_DEL;
            for j in 1..=m {
                let p = self.obs[(from + j as i64 - 1) as usize].p;
                d[row + j] = d[prev + j - 1] + sub_cost(self.ref_[at as usize], p);
                op[row + j] = OP_DIAG;
                let deletion = d[prev + j] + del(at);
                if deletion < d[row + j] {
                    d[row + j] = deletion;
                    op[row + j] = OP_DEL;
                }
                let insertion = d[row + j - 1] + ins(at + 1, j);
                if insertion < d[row + j] {
                    d[row + j] = insertion;
                    op[row + j] = OP_INS;
                }
            }
        }
        let mut path: Vec<Step> = Vec::new();
        let (mut i, mut j) = (n, m);
        while i != 0 || j != 0 {
            let o = op[i * width + j];
            if o == OP_DIAG {
                i -= 1;
                j -= 1;
                path.push(Step::Diag { ref_: ws + i as i64, obs: from + j as i64 });
            } else if o == OP_DEL {
                i -= 1;
                path.push(Step::Del { ref_: ws + i as i64 });
            } else {
                j -= 1;
                path.push(Step::Ins { at: ws + i as i64, obs: from + j as i64 });
            }
        }
        path.reverse();
        path
    }

    /// One insertion/deletion alignment of `reference` against `obs[from, to)`, the same DP as `wordSteps`. Each heard
    /// phoneme is consumed once, so a consonant on the next word cannot also satisfy a suffix.
    pub(crate) fn fit_span(&self, reference: &[char], from: i64, to: i64) -> Option<FitSpan> {
        let n = reference.len();
        let m = to - from;
        if n == 0 || m < 0 || from < 0 || to > self.obs.len() as i64 {
            return None;
        }
        let m = m as usize;
        let width = m + 1;
        let mut d = vec![0.0f64; (n + 1) * width];
        let mut op = vec![0u8; d.len()];
        let mut ps = vec!['\0'; m + 1];
        let mut noise = vec![0.0f64; m + 1];
        let mut plain = vec![0.0f64; m + 1];
        for j in 1..=m {
            let p = self.obs[from as usize + j - 1].p;
            ps[j] = p;
            noise[j] = if Some(p) == self.obs_p(from + j as i64 - 2) { HELD } else { UNIT };
            let c = insertion_cost(&[], 0, p, Some(0));
            plain[j] = if c < noise[j] { c } else { noise[j] };
        }
        let ins = |at: usize, j: usize| {
            let p = ps[j];
            if !((at > 0 && reference[at - 1] == p) || (at < n && reference[at] == p)) {
                return plain[j];
            }
            js::min(insertion_cost(reference, at, p, Some(n)), noise[j])
        };
        let del = |at: usize| {
            let before = if at > 0 { Some(reference[at - 1]) } else { None };
            let after = reference.get(at + 1).copied();
            if Some(reference[at]) == before || Some(reference[at]) == after { HELD } else { deletion_cost(reference, at) }
        };
        let mut sub_rows: HashMap<char, Vec<f64>> = HashMap::new();
        for j in 1..=m {
            d[j] = d[j - 1] + ins(0, j);
            op[j] = OP_INS;
        }
        for i in 1..=n {
            let row = i * width;
            let prev = row - width;
            let at = i - 1;
            let r = reference[at];
            let sub = sub_rows.entry(r).or_insert_with(|| {
                let mut s = vec![0.0f64; m + 1];
                for j in 1..=m {
                    s[j] = sub_cost(r, ps[j]);
                }
                s
            });
            let removal = del(at);
            d[row] = d[prev] + removal;
            op[row] = OP_DEL;
            for j in 1..=m {
                let mut best = d[prev + j - 1] + sub[j];
                let mut o = OP_DIAG;
                let deletion = d[prev + j] + removal;
                if deletion < best {
                    best = deletion;
                    o = OP_DEL;
                }
                let insertion = d[row + j - 1] + ins(at + 1, j);
                if insertion < best {
                    best = insertion;
                    o = OP_INS;
                }
                d[row + j] = best;
                op[row + j] = o;
            }
        }
        let mut matches: Vec<(i64, i64)> = Vec::new();
        let (mut i, mut j) = (n, m);
        while i != 0 || j != 0 {
            let o = op[i * width + j];
            if o == OP_DIAG {
                i -= 1;
                j -= 1;
                matches.push((i as i64, from + j as i64));
            } else if o == OP_DEL {
                i -= 1;
            } else if j != 0 {
                j -= 1;
            } else {
                break;
            }
        }
        Some(FitSpan { cost: d[n * width + m], matches })
    }

    /// The hole between the remaining word's last confident phone and the next word's confident onset cannot hold the
    /// dropped consonant and a long vowel. No confident edge on either side is not evidence the ending was unspoken.
    pub(crate) fn suffix_unspoken(&self, form_length: i64, matches: &[(i64, i64)]) -> bool {
        if self.frame_ms <= 0.0 {
            return false;
        }
        let mut stem_end: i64 = -1;
        let mut onset_start = f64::INFINITY;
        for &(ref_at, obs) in matches {
            let ph = &self.obs[obs as usize];
            if ph.conf < self.min_confidence {
                continue;
            }
            if ref_at < form_length {
                stem_end = stem_end.max(ph.end);
            } else {
                onset_start = js::min(onset_start, ph.start as f64);
            }
        }
        stem_end >= 0 && onset_start < f64::INFINITY && (onset_start - stem_end as f64 - 1.0) * self.frame_ms < SUFFIX_HOLD_MS
    }

    /// Heard phonemes after the issue, up to `to`, against the anchor with the word at `cutAt` removed.
    pub(crate) fn continuation_fit(&self, issue: &Issue, cut_at: i64, to: i64) -> Option<IssueDropFit> {
        let from = self.index.words.get(issue.word as usize)?.start as i64;
        if cut_at <= from || from >= self.hi || cut_at > self.hi {
            return None;
        }
        let heard = self.heard_chars(issue.obs_to, to);
        issue_drop_fit(&self.ref_chars(from, self.hi), &self.ref_chars(cut_at, self.hi), &heard, MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE)
    }

    /// An added word: delete its heard phones and align what follows to the anchor, which still contains that word.
    pub(crate) fn insertion_fit(&self, issue: &Issue, to: i64) -> Option<IssueDropFit> {
        let from = self.index.words.get(issue.word as usize)?.start as i64;
        if issue.obs_to <= issue.obs_from || to <= issue.obs_to || from >= self.hi {
            return None;
        }
        let heard = self.heard_chars(issue.obs_from, to);
        let kept = self.heard_chars(issue.obs_to, to);
        insertion_drop_fit(&self.ref_chars(from, self.hi), &heard, &kept, MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE)
    }
}

#[allow(dead_code)]
fn _unused(_: &HashSet<i64>) {}
