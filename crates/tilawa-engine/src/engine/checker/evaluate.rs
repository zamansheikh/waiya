//! `checker.ts`: `evaluate` (one decision round over the window), `commit`, `track` (the tracker's events),
//! `anchorOn`, `newOccurrencePass`, `parallelCandidates`, `onset` and `readOnPast`.

use indexmap::IndexMap;

use super::judge::Judged;
use super::*;
use crate::engine::align::{align as edit_path, AlignmentOp};
use crate::engine::events::{Hold, TrackerState};
use crate::engine::checker_swap_tail::{swap_tail_union, Accusation, Span, SwapTailContext};
use crate::engine::fuzzy::{align_substring, collapse_held, AlignOptions};
use crate::engine::parallel_phrases::{ParallelPath, PHRASE_PEAK, PHRASE_SWITCH};

impl Checker {
    /// Matched phonemes on the word after an error, heard after it: the next word has begun.
    pub(crate) fn onset(&self, steps: &[Step], issue: &Issue) -> bool {
        // A parallel phrase is only raised once its shared exit word has matched, which is already past the
        // interior word. The immediate next word can be the suffix the two phrases disagree on, so exact
        // phoneme hits there are the wrong test.
        if issue.phrase.is_some() {
            return true;
        }
        let next = self.next_word(issue.last);
        // After the Quran's last word there is no next word to begin: decide at the passage end instead.
        if next >= self.nw() {
            return false;
        }
        let mut n = 0;
        for s in steps {
            if let Step::Diag { ref_, obs } = *s {
                if obs >= issue.obs_to && self.word_at(ref_) == next && self.rc(ref_) == self.obs_p(obs) {
                    n += 1;
                }
            }
        }
        n >= ONSET.min(self.length(next))
    }

    /// refinements.omissionDue: the reciter has read on past a suspected omission. The confirmation delay has passed
    /// since it was suspected, the alignment ends after the gap, two words after it were heard right and both began
    /// after the suspicion (a pause at the gap can still end in going back to say what was left out), and the omission
    /// is sure.
    pub(crate) fn read_on_past(&self, o: &Open, visits: &[Visit]) -> bool {
        if let Confirm::Delay { ms } = self.confirm {
            if self.now_ms - o.since_ms < ms {
                return false;
            }
        }
        let Some(tail) = visits.last() else { return false };
        if tail.word <= o.issue.last {
            return false;
        }
        let mut after: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for v in visits {
            if v.word <= o.issue.last || v.obs_from < 0 || (self.obs[v.obs_from as usize].start as f64) * self.frame_ms < o.since_ms || self.wrong(v, None) {
                continue;
            }
            after.insert(v.word);
        }
        after.len() >= 2 && self.sure_of(o)
    }

    /// Parallel phrases the alignment has entered and left: the written phonemes against each attested substitute,
    /// over the frames from the shared entry word to the shared exit word. Suffix frames sit in that one span, so
    /// they cannot be lent to a neighbour and counted again. The best path that clears `PHRASE_SWITCH` is a wrong word.
    pub(crate) fn parallel_candidates(&self, aligned: &[Step]) -> Vec<Issue> {
        let Some(frames) = &self.frames else { return vec![] };
        let parallels = self.parallels();
        if frames.start_frame() < 0 || parallels.is_empty() {
            return vec![];
        }
        let mut lo_w = i64::MAX;
        let mut hi_w: i64 = -1;
        for s in aligned {
            if let Step::Diag { ref_, .. } = *s {
                let wi = self.word_at(ref_);
                if wi < lo_w {
                    lo_w = wi;
                }
                if wi > hi_w {
                    hi_w = wi;
                }
            }
        }
        if hi_w < lo_w {
            return vec![];
        }
        let covered = |start: i64, length: i64| -> Option<(i64, i64)> {
            let w0 = self.w_start(start);
            let w1 = self.w_end(start + length - 1);
            let entry = start;
            let exit = start + length - 1;
            let (mut from, mut to) = (-1i64, -1i64);
            let (mut entry_diag, mut exit_diag, mut run) = (false, false, false);
            for s in aligned {
                if matches!(s, Step::Jump | Step::Lead { .. }) {
                    if exit_diag {
                        break;
                    }
                    from = -1;
                    to = -1;
                    entry_diag = false;
                    exit_diag = false;
                    run = false;
                    continue;
                }
                let ref_at = match *s {
                    Step::Ins { at, .. } => at,
                    Step::Diag { ref_, .. } | Step::Del { ref_ } => ref_,
                    _ => unreachable!(),
                };
                if ref_at < w0 || ref_at >= w1 {
                    if exit_diag {
                        break;
                    }
                    if run {
                        from = -1;
                        to = -1;
                        entry_diag = false;
                        exit_diag = false;
                        run = false;
                    }
                    continue;
                }
                run = true;
                let wi = self.word_at(ref_at.min(w1 - 1));
                let is_diag = matches!(s, Step::Diag { .. });
                if is_diag && wi == entry {
                    entry_diag = true;
                }
                if is_diag && wi == exit {
                    exit_diag = true;
                }
                if let Some(o) = s.obs() {
                    if entry_diag {
                        if from < 0 {
                            from = o;
                        }
                        to = o + 1;
                    }
                }
            }
            if entry_diag && exit_diag && to > from { Some((from, to)) } else { None }
        };
        let collapse = |t: &[char]| collapse_held(t);
        // Mean decoder confidence over the heard phones that miss the written phrase and match the parallel.
        let switched_clarity = |path: &ParallelPath, span: (i64, i64)| -> f64 {
            let (a, b) = js_slice(self.obs.len(), span.0, span.1);
            let heard = &self.obs[a..b];
            let said: Vec<char> = heard.iter().map(|p| p.p).collect();
            let w_col = collapse(&path.written);
            let a_col = collapse(&path.alt);
            let s_col = collapse(&said);
            let off: std::collections::HashSet<usize> = edit_path(&path.written, &said)
                .iter()
                .filter_map(|o| match o {
                    AlignmentOp::Sub { obs_at, .. } | AlignmentOp::Ins { obs_at, .. } => Some(*obs_at),
                    _ => None,
                })
                .collect();
            let on: Vec<f64> = edit_path(&path.alt, &said)
                .iter()
                .filter_map(|o| match o {
                    AlignmentOp::Match { obs_at, .. } if off.contains(obs_at) => Some(heard[*obs_at].conf),
                    _ => None,
                })
                .collect();
            if !on.is_empty() {
                return on.iter().fold(0.0, |a, c| a + c) / on.len() as f64;
            }
            // Pure-deletion parallel (e.g. alayhima -> alayhi) has no substituted phones; require the decode to prefer alt.
            let edits = |a: &[char], b: &[char]| edit_path(a, b).iter().filter(|o| o.is_edit()).count();
            if edits(&a_col, &s_col) < edits(&w_col, &s_col) { 1.0 } else { 0.0 }
        };
        let mut out: Vec<Issue> = Vec::new();
        let mut taken: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let mut w = lo_w;
        while w <= hi_w {
            let cur = w;
            w += 1;
            let Some(paths) = parallels.get(&(cur as usize)) else { continue };
            if taken.contains(&cur) || self.decided.contains(&cur) {
                continue;
            }
            let mut best: Option<(&ParallelPath, (i64, i64), f64, f64)> = None;
            for path in paths {
                let Some(span) = covered(path.start as i64, 4) else { continue };
                let f0 = self.obs[span.0 as usize].start;
                let f1 = self.obs[span.1 as usize - 1].end + 1;
                if f1 - f0 < 4 || f0 < frames.start_frame() || f1 > frames.end_frame() {
                    continue;
                }
                let alt_nll = frames.nll(&self.ids(&collapse(&path.alt)), f0, f1, None, None);
                if !alt_nll.is_finite() {
                    continue;
                }
                // Blank-owned frames say nothing about which phrase was said. A flat phone frame (the whole inventory
                // sharing the mass) is not a heard word either.
                let mut speech = 0.0;
                let mut heard = 0;
                let blank_owns = 0.5f64.ln();
                for f in f0..f1 {
                    let row = frames.row(f);
                    if row[0] >= blank_owns {
                        continue;
                    }
                    let mut top = row[1];
                    for i in 2..row.len() {
                        if row[i] > top {
                            top = row[i];
                        }
                    }
                    speech += top.exp();
                    heard += 1;
                }
                if heard < 4 || speech / (heard as f64) < PHRASE_PEAK {
                    continue;
                }
                let margin = frames.nll(&self.ids(&collapse(&path.written)), f0, f1, None, None) - alt_nll;
                // The attested-parallel discount is for a substitute heard surely. Where the phones that leave the written
                // phrase for this one were decoded below `UNSURE` (ل heard as ن on a phone band), it is the confusable
                // sound `supportNeed` doubles for, and it takes that same bar.
                let need = if switched_clarity(path, span) < UNSURE { 2.0 * self.support } else { PHRASE_SWITCH };
                if !(margin >= need) || best.is_some_and(|b| margin <= b.2) {
                    continue;
                }
                best = Some((path, span, margin, need));
            }
            let Some((path, span, _, need)) = best else { continue };
            taken.insert(cur);
            let mut i = Issue::new(MemorizationErrorClass::WrongWord, cur, cur, span.0, span.1);
            i.observed = Some(path.alt_word.iter().collect());
            i.support_range = Some((span.0, span.1));
            i.phrase = Some(PhraseCandidate { written: path.written.iter().collect(), alt: path.alt.iter().collect(), need });
            out.push(i);
        }
        out
    }

    pub(crate) fn evaluate(&mut self, out: &mut Vec<CheckerEvent>, final_: bool) {
        // The session ended, or the cursor left the span, before a unique continuation arrived.
        // Frozen slot accusations were judged on the committed window; this copy is the one they name.
        if !self.watching.is_empty() && (final_ || (self.cursor >= 0 && !self.span_still_open(self.cursor))) {
            self.resolve_watching();
            self.release_frozen(out, false, -1, f64::INFINITY);
        }
        if self.anchor.is_none() || self.obs.is_empty() {
            return;
        }
        self.set_window();
        let aligned = self.align();
        self.steps = aligned.clone();
        let judged: Option<Judged> = self.judge(aligned, true);
        let before_gap = self.pending_gap;
        self.note_lock();
        let mut issues: IndexMap<i64, Issue> = judged.as_ref().map(|j| j.issues.clone()).unwrap_or_default();
        if let Some(bg) = before_gap {
            if self.pending_gap.is_none_or(|p| bg.left != p.left || bg.right != p.right) {
                self.close_gap(out, &mut issues, bg.left, bg.right, true);
            }
        }
        if let Some(pg) = self.pending_gap {
            self.close_gap(out, &mut issues, pg.left, pg.right, final_);
        }
        self.keep_ledger(&mut issues);
        // One unread run, two emitters. The seam starts after the ledger ayah and the words between them are bound
        // refrain or shared duplicate-span text (or there are none). The ledger key is the earlier one, so the seam
        // is dropped. A unique word between them keeps both. The span is the one the fit already accepted, including
        // a skip confirmed before this window's anchor.
        if !self.ledger_spans.is_empty() {
            let snapshot: Vec<(i64, Issue)> = issues.iter().map(|(k, v)| (*k, v.clone())).collect();
            for (wi, issue) in snapshot {
                if issue.cls != MemorizationErrorClass::SkippedPassage || self.ledger_spans.contains_key(&wi) {
                    continue;
                }
                for (_, &last) in self.ledger_spans.iter() {
                    if issue.word <= last {
                        continue;
                    }
                    let mut same = true;
                    for w in (last + 1)..issue.word {
                        if self.w_empty(w) {
                            continue;
                        }
                        let bound_has = judged.as_ref().is_some_and(|j| j.bound.contains(&w));
                        if !bound_has || !self.copy_text.contains(&w) {
                            same = false;
                            break;
                        }
                    }
                    if same {
                        issues.shift_remove(&wi);
                        break;
                    }
                }
            }
        }
        if judged.is_none() && issues.is_empty() {
            return;
        }
        if let Some(j) = &judged {
            self.steps = j.steps.clone();
        }
        let head = judged.as_ref().map_or(self.cursor, |j| j.head);
        let reached = judged.as_ref().map_or(self.cursor, |j| j.furthest);
        let mut right: indexmap::IndexSet<i64> = judged.as_ref().map(|j| j.right.clone()).unwrap_or_default();
        // Use the final (possibly repaired) path and identical frames/context for both acoustic hypotheses. Unlike the
        // legacy path, a lexical candidate needs affirmative support; absent or indeterminate posteriors mean abstain.
        if let Some(j) = &judged {
            for candidate in &j.lexical {
                if self.supported(candidate, true, None) == Some(true) {
                    issues.insert(candidate.word, candidate.clone());
                    right.shift_remove(&candidate.word);
                }
            }
        }
        let steps_now = self.steps.clone();
        for candidate in self.parallel_candidates(&steps_now) {
            let existing = issues.values().find(|i| i.word <= candidate.word && candidate.word <= i.last);
            if let Some(e) = existing {
                if !(e.cls == MemorizationErrorClass::OmittedWord && e.word == candidate.word && e.last == candidate.word) {
                    continue;
                }
            }
            if self.supported(&candidate, true, None) != Some(true) {
                continue;
            }
            issues.insert(candidate.word, candidate.clone());
            right.shift_remove(&candidate.word);
        }
        // Only the support-path addition is removed. Keep the wrong word's decision evidence and report the
        // combined heard span, so absorbing a tail cannot promote an uncertain wrong word into a warning.
        if let Some(j) = &judged {
            let snapshot: Vec<(i64, Issue)> = issues.iter().map(|(k, v)| (*k, v.clone())).collect();
            for (wi, added) in snapshot {
                if added.cls != MemorizationErrorClass::AddedWord || added.lexicon || self.decided.contains(&wi) {
                    continue;
                }
                let Some(wrong) = issues.get(&self.prev_word(wi)).cloned() else { continue };
                if wrong.cls != MemorizationErrorClass::WrongWord {
                    continue;
                }
                let location = self.to_ref(wrong.word);
                let confirmed: Option<usize> = if self.decided.contains(&wrong.word) {
                    self.emitted.iter().position(|e| e.state == CheckerState::Confirmed && e.error_class == ErrorClass::WrongWord && e.location == location)
                } else {
                    None
                };
                // An uncertain decision is not an accusation that can own another word's speech.
                if self.decided.contains(&wrong.word) && confirmed.is_none() {
                    continue;
                }
                let acc = |i: &Issue| Accusation { cls: i.cls, word: i.word, last: i.last, obs_from: i.obs_from, obs_to: i.obs_to, lexicon: i.lexicon };
                let visit_spans: Vec<Span> = j.visits.iter().map(|v| Span { obs_from: v.obs_from, obs_to: v.obs_to }).collect();
                let next_word = |w: i64| self.next_word(w);
                let labelled = |k: i64| self.labelled_pause(k);
                let heard = |span: Span| {
                    let mut i = wrong.clone();
                    i.obs_from = span.obs_from;
                    i.obs_to = span.obs_to;
                    self.heard_span(&i)
                };
                let spells = |w: i64, h: &str| self.lexical.surplus_word(w as usize, h).is_some();
                let ctx = SwapTailContext { next_word: &next_word, visits: &visit_spans, labelled_pause: &labelled, heard: &heard, spells_word: &spells };
                let union = swap_tail_union(Some(&acc(&wrong)), &acc(&added), &ctx);
                let Some(union) = union else { continue };
                let mut w2 = wrong.clone();
                w2.heard_union = Some(HeardUnion { obs_from: union.obs_from, obs_to: union.obs_to, observed: union.observed.clone() });
                issues.insert(wrong.word, w2);
                issues.shift_remove(&wi);
                if let Some(ci) = confirmed {
                    self.emitted[ci].observed = Some(union.observed);
                }
            }
        }
        // An addition after the Quran's last word (past the end of An-Nas) has no following word to sit before, so it
        // cannot be located or reported; without this its index is out of range and the session dies.
        let nw = self.nw();
        issues.retain(|&wi, _| wi < nw);
        self.furthest = self.furthest.max(reached);
        let opens: Vec<(i64, Open)> = self.open.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (wi, o) in opens {
            match issues.get(&wi) {
                None => {
                    // Commit moved the anchor past a held slot. The accusation was made on the locked-step window;
                    // keep it until the continuation, instead of dropping it because this window no longer covers it.
                    if self.held_slot(wi) && wi < self.anchor.unwrap() {
                        self.freeze_slot(wi, &o);
                        continue;
                    }
                    self.open.shift_remove(&wi);
                    let e = self.event(&o, CheckerState::Resolved, None);
                    out.push(e);
                    self.ledger_spans.shift_remove(&wi);
                }
                Some(now) => {
                    let moved = now.cls != o.issue.cls;
                    let mut n = o.clone();
                    n.issue = now.clone();
                    self.open.insert(wi, n.clone());
                    if moved {
                        let e = self.event(&n, CheckerState::Suspected, None);
                        out.push(e);
                    }
                }
            }
        }
        for (wi, issue) in issues.iter() {
            let wi = *wi;
            if self.open.contains_key(&wi) || self.decided.contains(&wi) {
                continue;
            }
            if issue.cls == MemorizationErrorClass::SkippedPassage
                && (self.overlaps_confirmed_skip(issue.word, issue.last)
                    || self.open.values().any(|o| o.issue.cls == MemorizationErrorClass::SkippedPassage && issue.word <= o.issue.last && o.issue.word <= issue.last))
            {
                continue;
            }
            self.seq += 1;
            let w = &self.index.words[wi as usize];
            let o = Open {
                id: format!("{}:{}:{}#{}", w.surah, w.ayah, w.word, self.seq),
                issue: issue.clone(),
                since_ms: self.now_ms,
                occurrence: if self.occurrences_on { Some(self.occurrence) } else { None },
                due: false,
            };
            self.open.insert(wi, o.clone());
            let e = self.event(&o, CheckerState::Suspected, None);
            out.push(e);
        }
        let opens: Vec<Open> = self.open.values().cloned().collect();
        for o in opens {
            let issue = o.issue.clone();
            let omission = issue.cls == MemorizationErrorClass::OmittedWord || issue.cls == MemorizationErrorClass::SkippedPassage;
            // The swallowed next word never advances `head`. The joint fit already heard it; wait until a later word or
            // the passage end so earlier audio can still resolve the suspicion.
            let steps_now = self.steps.clone();
            let followed = issue.pair_onset || self.onset(&steps_now, &issue);
            let past = head != issue.word || (issue.pair_onset && final_);
            let due = if omission {
                final_ || self.ayah_of(reached) >= self.ayah_of(issue.last) + 2
            } else {
                past
                    && followed
                    && (match self.confirm {
                        Confirm::NextWord => true,
                        Confirm::Delay { ms } => {
                            self.now_ms - o.since_ms >= ms
                                || (final_ && self.declared && (!self.latched || self.policy.finalise_free.unwrap_or(true)) && right.iter().any(|&wi| wi > issue.last))
                        }
                    })
            };
            // A slot the two copies disagree on stays open until the continuation picks a copy.
            if self.held_slot(issue.word) {
                continue;
            }
            if due {
                self.decide(&o, out, None);
            // The session ended first. A declared passage (or a latched free one, with `finaliseFree`) confirms once a later
            // word was recited right; otherwise it ends uncertain.
            } else if final_ {
                self.decide(&o, out, Some(CheckerState::Uncertain));
            // refinements.omissionDue: the reciter has read on past it; say so now, ahead of the two-ayah confirmation.
            } else if omission && self.omission_due && !o.due && self.declared && !self.latched && judged.as_ref().is_some_and(|j| self.read_on_past(&o, &j.visits)) {
                let mut n = o.clone();
                n.due = true;
                self.open.insert(issue.word, n.clone());
                let e = self.event(&n, CheckerState::Suspected, None);
                out.push(e);
            }
        }
        if self.latched {
            let anchor = self.anchor.unwrap();
            let first = self.ayah_first[(self.ayah_of(anchor) - 1).max(0) as usize];
            let furthest = self.furthest;
            if let Some(p) = self.passage.as_mut() {
                p.from = p.from.max(first);
                p.to = p.to.max(furthest).max(anchor);
            }
        }
        // Same commit a locked step uses, including while a span is held. Skipping it left `lead` set and the
        // whole opening in one alignment, so the word-1 gap the spelled-surplus rule reads was no longer that gap.
        if !final_ && self.obs.len() > MAX_WINDOW {
            let steps_now = self.steps.clone();
            self.commit(&steps_now, out);
        }
    }

    /// Freeze the window's older part at a word boundary, deciding errors left behind it.
    pub(crate) fn commit(&mut self, steps: &[Step], out: &mut Vec<CheckerEvent>) {
        let limit = self.obs.len() as i64 - KEEP as i64;
        let mut cut: i64 = -1;
        let mut at: i64 = -1;
        for k in 0..steps.len() {
            let Step::Diag { ref_, obs } = steps[k] else { continue };
            if obs >= limit {
                continue;
            }
            if let Some(Step::Diag { ref_: nr, .. }) = steps.get(k + 1) {
                if self.word_starts.contains(&(ref_ + 1)) && *nr == ref_ + 1 {
                    cut = obs + 1;
                    at = ref_ + 1;
                }
            }
        }
        if cut < 0 {
            return;
        }
        let floor = self.obs[cut as usize].start;
        let (_, baseline) = self.madd_now(steps);
        for b in baseline {
            if b.frame < floor && !self.past_madd.iter().any(|p| p.frame == b.frame) {
                self.past_madd.push(b);
            }
        }
        let word = self.word_at(at);
        let opens: Vec<Open> = self.open.values().cloned().collect();
        for o in &opens {
            if o.issue.word < word && self.held_slot(o.issue.word) {
                self.freeze_slot(o.issue.word, o);
            }
        }
        let opens: Vec<Open> = self.open.values().cloned().collect();
        for o in &opens {
            if o.issue.word < word && !self.held_slot(o.issue.word) {
                self.decide(o, out, None);
            }
        }
        for o in self.open.values_mut() {
            let range = o.issue.support_range;
            let union = o.issue.heard_union.clone();
            o.issue.obs_from = (o.issue.obs_from - cut).max(0);
            o.issue.obs_to = (o.issue.obs_to - cut).max(0);
            if let Some(u) = union {
                o.issue.heard_union = Some(HeardUnion { obs_from: (u.obs_from - cut).max(0), obs_to: (u.obs_to - cut).max(0), observed: u.observed });
            }
            if let Some(r) = range {
                o.issue.support_range = Some(((r.0 - cut).max(0), (r.1 - cut).max(0)));
            }
        }
        self.obs.drain(0..cut as usize);
        self.obs_gen += 1;
        self.anchor = Some(word);
        self.lead = 0;
        self.from_lock = false;
    }

    fn fits_passage(&self, from: i64, to: i64) -> bool {
        let Some(p) = self.passage else { return false };
        let text = self.ref_chars(self.w_start(from), self.w_end(to));
        let a = align_substring(&self.ref_, self.w_start(p.from) as usize, self.w_end(p.to) as usize, &text, |o| self.word_starts.contains(&(o as i64)), &AlignOptions::default());
        match a {
            Some(a) => a.cost / UNIT / (text.len() as f64) < FITS_PASSAGE,
            None => false,
        }
    }

    pub(crate) fn track(&mut self, events: &[EngineEvent], out: &mut Vec<CheckerEvent>) -> Option<i64> {
        let mut next: Option<i64> = None;
        for e in events {
            let EngineEvent::Position(p) = e else { continue };
            // The continuation picked a copy. Held slots are judged against that member, not sealed here.
            if let Some(rel) = &p.relocated {
                self.tracker_locked = true;
                let from = self.word_index(&rel.from);
                let to = self.word_index(&rel.to);
                self.resolve_watching();
                if from >= 0 && to >= 0 && from != to {
                    self.rebase(from, to, out);
                } else {
                    self.release_frozen(out, false, -1, f64::INFINITY);
                }
                continue;
            }
            if p.state == TrackerState::Locked && !p.observed.is_empty() {
                self.cursor = self.word_index(&p.observed[0].word);
                // Only the first lock, before it has heard a location-unique word, holds differing slots.
                if p.span_hold.is_some() {
                    self.note_span(self.cursor);
                    let s = self.word_index(&p.observed[0].span.start);
                    self.note_span(s);
                }
            }
            // A misfit hold keeps this lock and keeps delivering tokens. An open issue stays only when its edit
            // explains the drop; the rest end uncertain. Slot accusations fall back to this copy instead of being sealed.
            if p.hold == Some(Hold::Start) {
                let skip = self.slot_words();
                self.resolve_watching();
                self.release_frozen(out, false, -1, f64::INFINITY);
                self.seal_open(out, Some(&skip));
            }
            if p.state != TrackerState::Locked {
                self.tracker_locked = false;
                // Lost, it latches again on the next lock.
                if self.latched && self.passage.is_some() {
                    self.passage = None;
                    self.declared = false;
                }
                if self.declared {
                    continue;
                }
                if self.anchor.is_some() {
                    self.drop_anchor(out);
                }
                next = None;
                continue;
            }
            self.tracker_locked = true;
            let start = self.word_index(&p.observed[0].span.start);
            let end = self.word_index(&p.observed[0].word);
            if self.latched && self.passage.is_none() {
                self.passage = Some(Passage { from: start, to: end });
                self.declared = true;
                next = Some(start);
                continue;
            }
            if self.declared {
                if end - start + 1 < JUMP_WORDS || !self.off_passage(start) || !self.off_passage(end) || self.fits_passage(start, end) {
                    continue;
                }
                if self.latched {
                    self.passage = Some(Passage { from: start, to: end });
                } else {
                    self.declared = false;
                }
                if self.anchor.is_some() {
                    self.drop_anchor(out);
                }
                next = Some(start);
                continue;
            }
            if self.passage.is_some() && !self.off_passage(end) {
                // Back on the declared passage after a jump.
                self.declared = true;
                if self.anchor.is_some() {
                    self.drop_anchor(out);
                }
                next = Some(start);
                continue;
            }
            if self.anchor.is_none() {
                if next.is_none() {
                    next = Some(start);
                }
            } else if self.w_start(end) < self.lo || self.w_start(end) >= self.hi {
                // A jump the window can't follow: start over where the tracker went.
                self.drop_anchor(out);
                next = Some(start);
            }
        }
        next
    }

    /// Occurrence-aware: an anchor at or before words already decided starts a new recitation of them (a repeat pass,
    /// a review loop in a long session). Those words are judged afresh, and their old skip spans no longer dedupe.
    pub(crate) fn new_occurrence_pass(&mut self, from: i64) {
        let mut again = false;
        let decided: Vec<i64> = self.decided.iter().copied().collect();
        for wi in decided {
            if wi >= from {
                self.decided.shift_remove(&wi);
                again = true;
            }
        }
        if !again {
            return;
        }
        self.occurrence += 1;
        let mut i = self.confirmed_skips.len();
        while i > 0 {
            i -= 1;
            if self.confirmed_skips[i].1 >= from {
                self.confirmed_skips.remove(i);
            }
        }
        let done: Vec<i64> = self.ledger_done.iter().copied().collect();
        for a in done {
            if a >= self.ayah_of(from) {
                self.ledger_done.shift_remove(&a);
            }
        }
    }

    /// Start aligning: from the declared passage, or where the tracker locked.
    pub(crate) fn anchor_on(&mut self, next: Option<i64>, events: &[EngineEvent]) {
        if self.anchor.is_none() && next.is_none() && self.declared && !self.obs.is_empty() {
            self.anchor = Some(self.passage.unwrap().from);
            self.lead = self.obs.len() as i64;
            self.from_lock = false;
            self.furthest = -1;
        } else if self.anchor.is_none() && next.is_some() {
            let next = next.unwrap();
            if self.occurrences_on {
                self.new_occurrence_pass(next);
            }
            self.anchor = Some(next);
            let last_pos = events.iter().filter_map(|e| if let EngineEvent::Position(p) = e { Some(p) } else { None }).last().unwrap();
            let end = last_pos.observed[0].word;
            let end_word = self.word_index(&end);
            let span = self.w_end(end_word) - self.w_start(next);
            self.lead = (self.obs.len() as i64 - span - 4).max(0);
            self.from_lock = true;
            self.furthest = if self.v3 { next.max(end_word) } else { -1 };
        }
    }
}
