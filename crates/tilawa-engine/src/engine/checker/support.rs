//! `checker.ts`: posterior support for an accusation (`supported`, `clears`, `supportNeed`), the confirmation gates
//! that read it, and the ayah ledger (`closeGap`, `keepLedger`, `noteLock`, `rebase`, `dropAnchor`).

use indexmap::{IndexMap, IndexSet};

use super::judge::strip_edge;
use super::*;
use crate::engine::align::{align as edit_path, AlignmentOp};
use crate::engine::ayah_ledger::absence_margin;
use crate::engine::boundary_windows::{boundary_windows, legal_readings};
use crate::engine::fuzzy::collapse_held;
use crate::engine::gating::{gate, GateInput};
use crate::engine::multihead::row_entropy;
use crate::engine::parallel_phrases::PHRASE_SWITCH;

impl Checker {
    /// `[...s].map(...)` of a string of phonemes.
    fn chars_of(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    pub(crate) fn word_range(a: i64, b: i64) -> Vec<i64> {
        (0..(b - a).max(0)).map(|i| a + i).collect()
    }

    /// Mean final-head entropy over `[f0, f1)`.
    fn mean_entropy(&self, f0: i64, f1: i64) -> Option<f64> {
        let frames = self.frames.as_ref()?;
        if f1 <= f0 {
            return None;
        }
        let mut h = 0.0;
        for f in f0..f1 {
            h += row_entropy(&frames.row(f));
        }
        Some(h / (f1 - f0) as f64)
    }

    /// Whether an LLR (`nll(written) - nll(decoded)` on the final head, each the best of its readings) clears the
    /// margin. Without Tilawa-v2 evidence this is the static `llr >= need`; with it, the dual-head fused LLR against an
    /// uncertainty-raised margin.
    pub(crate) fn clears(&self, issue: &Issue, written: &[Vec<usize>], decoded: &[Vec<usize>], f0: i64, f1: i64, llr: f64, need: f64) -> bool {
        if !self.gating_on() {
            return llr >= need;
        }
        // The early head scores the same readings: the best written one against the best decoded one.
        let best = |xs: &[Vec<usize>]| -> Option<f64> {
            let mut m: Option<f64> = None;
            for x in xs {
                let v = self.heads.inter1_nll(x, f0, f1)?;
                m = Some(match m {
                    None => v,
                    Some(m) => js::min(m, v),
                });
            }
            m
        };
        let w = best(written);
        let d = best(decoded);
        let llr_inter1 = match (w, d) {
            (Some(w), Some(d)) => Some(w - d),
            _ => None,
        };
        // `speech_state` is read where the error is: an absence's gap between heard phonemes, or the heard phonemes.
        let absent = issue.cls == MemorizationErrorClass::OmittedWord || issue.cls == MemorizationErrorClass::SkippedPassage;
        let a = self.obs_at(if absent { issue.obs_from - 1 } else { issue.obs_from });
        let b = self.obs_at(if absent { issue.obs_from } else { issue.obs_to - 1 });
        let ab = a.zip(b);
        let (gap_from, gap_to) = match ab {
            Some((a, b)) => (if absent { a.end + 1 } else { a.start }, if absent { b.start } else { b.end + 1 }),
            None => (0, 0),
        };
        let mut stats = self.heads.stats(f0, f1);
        stats.entropy = self.mean_entropy(f0, f1);
        if ab.is_some() {
            let g = self.heads.stats(gap_from, gap_to);
            stats.silence_mean = g.silence_mean;
            stats.speech_mean = g.speech_mean;
            stats.non_speech_mean = g.non_speech_mean;
        } else {
            stats.silence_mean = None;
            stats.speech_mean = None;
            stats.non_speech_mean = None;
        }
        let short_word = issue.cls == MemorizationErrorClass::OmittedWord && self.w_end(issue.last) - self.w_start(issue.word) <= 3;
        let gap_ms = if absent && ab.is_some() && self.frame_ms > 0.0 { Some(js::max(0.0, (gap_to - gap_from) as f64) * self.frame_ms) } else { None };
        gate(&GateInput { cls: issue.cls, llr_final: llr, llr_inter1, need, stats, short_word: Some(short_word), gap_ms }, &self.gating).pass
    }

    fn obs_at(&self, i: i64) -> Option<&Heard> {
        if i < 0 { None } else { self.obs.get(i as usize) }
    }

    /// Whether the posteriors over the error's word and a recited word either side favour what was decoded over the
    /// written words by `SUPPORT`; null when there's no telling (no posteriors there, or a skipped passage).
    pub(crate) fn supported(&self, issue: &Issue, require_finite: bool, margin: Option<f64>) -> Option<bool> {
        // Spelled surplus is structural. A likelihood contest over the neighbours is what loses the word.
        if issue.lexicon {
            return None;
        }
        // The madd's length was already compared with this reciter's own. One vowel does not move the forward sum.
        if issue.madd {
            return None;
        }
        let frames = self.frames.as_ref()?;
        if frames.start_frame() < 0 || (issue.cls == MemorizationErrorClass::SkippedPassage && !self.verify_skips()) {
            return None;
        }
        let heard_at = |wi: i64| -> Vec<i64> {
            self.steps
                .iter()
                .filter_map(|s| match *s {
                    Step::Diag { ref_, obs } if self.word_at(ref_) == wi => Some(obs),
                    _ => None,
                })
                .collect()
        };
        let before = self.prev_word(issue.word);
        let after = if issue.cls == MemorizationErrorClass::AddedWord { issue.word } else { self.next_word(issue.last) };
        let left = if before < issue.word { heard_at(before) } else { vec![] };
        let right = if after < self.nw() { heard_at(after) } else { vec![] };
        let from = if !left.is_empty() { before } else { issue.word };
        let to = if !right.is_empty() {
            after
        } else if issue.cls == MemorizationErrorClass::AddedWord {
            issue.word
        } else {
            issue.last
        };
        let at: Vec<i64> = match issue.support_range {
            Some((a, b)) => vec![a, b - 1],
            None => {
                let mut v = left.clone();
                v.extend(right.iter());
                if issue.obs_to > issue.obs_from {
                    v.push(issue.obs_from);
                    v.push(issue.obs_to - 1);
                }
                v
            }
        }
        .into_iter()
        .filter(|&k| k >= 0 && k < self.obs.len() as i64)
        .collect();
        if at.is_empty() && !issue.word_local {
            return None;
        }
        let ids = |s: &[char]| self.ids(s);
        let observed_chars = Self::chars_of(issue.observed.as_deref().unwrap_or(""));
        // The ending is a few phones. Over the word plus its neighbours the next word's labels take those frames and
        // the written word looks almost as likely; on the word's own frames the consonant has to be accounted for.
        if issue.word_local && issue.obs_to > issue.obs_from {
            let a0 = self.obs[issue.obs_from as usize].start;
            let b0 = self.obs[issue.obs_to as usize - 1].end + 1;
            if a0 < frames.start_frame() || b0 > frames.end_frame() {
                return None;
            }
            let word = self.ref_chars(self.w_start(issue.word), self.w_end(issue.last));
            let need = margin.unwrap_or_else(|| self.support_need(issue));
            let expected_nll = frames.nll(&ids(&word), a0, b0, None, None);
            let observed_nll = frames.nll(&ids(&observed_chars), a0, b0, None, None);
            if require_finite && (!expected_nll.is_finite() || !observed_nll.is_finite()) {
                return None;
            }
            return Some(self.clears(issue, &[ids(&word)], &[ids(&observed_chars)], a0, b0, expected_nll - observed_nll, need));
        }
        // Same joint span as the edit comparison. A wide window that leaves the next word out lets its onset consonant
        // explain the ending a second time.
        if let (Some(pair), Some(sr)) = (&issue.pair, issue.support_range) {
            if sr.1 > sr.0 {
                let a0 = self.obs[sr.0 as usize].start;
                let b0 = self.obs[sr.1 as usize - 1].end + 1;
                if a0 < frames.start_frame() || b0 > frames.end_frame() {
                    return None;
                }
                let through = self.next_word(issue.last);
                let written_pair = self.ref_chars(self.w_start(issue.word), self.w_end(through));
                let need = margin.unwrap_or_else(|| self.support_need(issue));
                let pair_chars = Self::chars_of(pair);
                let expected_nll = frames.nll(&ids(&written_pair), a0, b0, None, None);
                let observed_nll = frames.nll(&ids(&pair_chars), a0, b0, None, None);
                if require_finite && (!expected_nll.is_finite() || !observed_nll.is_finite()) {
                    return None;
                }
                return Some(self.clears(issue, &[ids(&written_pair)], &[ids(&pair_chars)], a0, b0, expected_nll - observed_nll, need));
            }
        }
        if at.is_empty() {
            return None;
        }
        let f0 = self.obs[*at.iter().min().unwrap() as usize].start;
        let f1 = self.obs[*at.iter().max().unwrap() as usize].end + 1;
        if f0 < frames.start_frame() || f1 > frames.end_frame() {
            return None;
        }
        if let (Some(phrase), Some(_)) = (&issue.phrase, issue.support_range) {
            let collapse = |t: &str| collapse_held(&Self::chars_of(t));
            let alt_ids = ids(&collapse(&phrase.alt));
            let alt_nll = frames.nll(&alt_ids, f0, f1, None, None);
            // A written phrase the frames cannot carry at all still loses to a finite parallel. NaN (both impossible)
            // is not evidence either way.
            if !alt_nll.is_finite() {
                return if require_finite { None } else { Some(false) };
            }
            let written_ids = ids(&collapse(&phrase.written));
            return Some(self.clears(issue, std::slice::from_ref(&written_ids), &[alt_ids], f0, f1, frames.nll(&written_ids, f0, f1, None, None) - alt_nll, phrase.need));
        }
        let span = |a: i64, b: i64| if a < b { self.ref_chars(self.w_start(a), self.w_end(b - 1)) } else { vec![] };
        let written = self.ref_chars(self.w_start(from), self.w_end(to));
        let observed = observed_chars.clone();
        let decoded: Vec<char> = if issue.cls == MemorizationErrorClass::AddedWord {
            [span(from, issue.word), observed.clone(), span(issue.word, to + 1)].concat()
        } else {
            [span(from, issue.word), if issue.cls == MemorizationErrorClass::WrongWord { observed.clone() } else { vec![] }, span(issue.last + 1, to + 1)].concat()
        };
        let need = margin.unwrap_or_else(|| self.support_need(issue));
        // A skip's written labels can outnumber the frames between its flanks: CTC cannot read them there at all.
        let nll = |labels: &[usize], a: i64, b: i64| {
            if issue.cls == MemorizationErrorClass::SkippedPassage && labels.len() as i64 > b - a { f64::INFINITY } else { frames.nll(labels, a, b, None, None) }
        };
        let expected_nll = nll(&ids(&written), f0, f1);
        let observed_nll = nll(&ids(&decoded), f0, f1);
        if require_finite && (!expected_nll.is_finite() || !observed_nll.is_finite()) {
            return None;
        }
        if !self.windows_cfg {
            return Some(self.clears(issue, &[ids(&written)], &[ids(&decoded)], f0, f1, expected_nll - observed_nll, need));
        }
        // Boundary-robust: every plausible window, against the best legal reading of the flanks (and the word itself).
        let left_words = Self::word_range(from, issue.word);
        let right_words = if issue.cls == MemorizationErrorClass::AddedWord { Self::word_range(issue.word, to + 1) } else { Self::word_range(issue.last + 1, to + 1) };
        let middle = if issue.cls == MemorizationErrorClass::AddedWord { vec![] } else { Self::word_range(issue.word, issue.last + 1) };
        let as_us = |v: &[i64]| -> Vec<usize> { v.iter().map(|&x| x as usize).collect() };
        let mut all_words = left_words.clone();
        all_words.extend(middle.iter());
        all_words.extend(right_words.iter());
        let mut vary: std::collections::HashSet<usize> = as_us(&left_words).into_iter().collect();
        vary.extend(as_us(&right_words));
        if middle.len() == 1 {
            vary.extend(as_us(&middle));
        }
        let written_forms: Vec<Vec<usize>> = legal_readings(&self.index, &as_us(&all_words), &vary, 8).iter().map(|f| ids(f)).collect();
        let left_set: std::collections::HashSet<usize> = as_us(&left_words).into_iter().collect();
        let right_set: std::collections::HashSet<usize> = as_us(&right_words).into_iter().collect();
        let left_forms = legal_readings(&self.index, &as_us(&left_words), &left_set, 3);
        let right_forms = legal_readings(&self.index, &as_us(&right_words), &right_set, 3);
        let middle_said: Vec<char> = if issue.cls == MemorizationErrorClass::OmittedWord || issue.cls == MemorizationErrorClass::SkippedPassage { vec![] } else { observed.clone() };
        let mut decoded_set: IndexSet<Vec<char>> = IndexSet::new();
        for l in &left_forms {
            for r in &right_forms {
                decoded_set.insert([l.clone(), middle_said.clone(), r.clone()].concat());
            }
        }
        let decoded_forms: Vec<Vec<usize>> = decoded_set.iter().map(|d| ids(d)).collect();
        for (a, b) in boundary_windows(f0, f1, &self.boundary_frames, self.snap_frames, self.max_windows, frames.start_frame(), frames.end_frame()) {
            let e = written_forms.iter().fold(f64::INFINITY, |m, w| js::min(m, nll(w, a, b)));
            let o = decoded_forms.iter().fold(f64::INFINITY, |m, d| js::min(m, nll(d, a, b)));
            if !self.clears(issue, &written_forms, &decoded_forms, a, b, e - o, need) {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Declared-mode flank anchoring: with no tracker lock, every flank word the passage has must be heard locally, at
    /// least `ONSET` (or all, if shorter) of its phonemes matched exactly. An error between unanchored flanks is the
    /// alignment drifting over other audio, not a mistake.
    pub(crate) fn flank_held(&self, issue: &Issue) -> bool {
        if !self.flank_anchor || self.tracker_locked || !self.declared {
            return true;
        }
        let Some(passage) = self.passage else { return true };
        let anchored = |wi: i64| {
            let need = ONSET.min(self.length(wi));
            let mut n = 0;
            for s in &self.steps {
                if let Step::Diag { ref_, obs } = *s {
                    if self.word_at(ref_) == wi && self.rc(ref_) == self.obs_p(obs) {
                        n += 1;
                    }
                }
            }
            n >= need
        };
        let before = self.prev_word(issue.word);
        let after = if issue.cls == MemorizationErrorClass::AddedWord { issue.word } else { self.next_word(issue.last) };
        let inside = |wi: i64| wi >= passage.from && wi <= passage.to;
        let flanks: Vec<i64> = [if before < issue.word { before } else { -1 }, if after < self.nw() { after } else { -1 }].into_iter().filter(|&wi| wi >= 0 && inside(wi)).collect();
        !flanks.is_empty() && flanks.iter().all(|&wi| anchored(wi))
    }

    /// The heard word with phrase-labelled pauses removed and waqf tails stripped.
    pub(crate) fn heard_span(&self, issue: &Issue) -> String {
        let from = issue.obs_from.max(0);
        let to = issue.obs_to.min(self.obs.len() as i64);
        let live: String = if from < to { self.obs[from as usize..to as usize].iter().filter(|p| !p.junk).map(|p| p.p).collect() } else { String::new() };
        let chosen = if !live.is_empty() { live } else { issue.observed.clone().unwrap_or_default() };
        strip_edge(&Self::chars_of(&chosen)).into_iter().collect()
    }

    fn consonant_count(s: &str) -> usize {
        collapse_held(&Self::chars_of(s)).into_iter().filter(|&p| is_cons(p)).count()
    }

    /// Nats the decoded hypothesis must win by. A per-word substitution that does not spell another mushaf word
    /// (not the written word, not a word or prefix within ±3) clears twice `SUPPORT`, unless the span has more
    /// consonants than the written word: that extra speech is the next word's, and today's margin still owns it.
    /// A manner mismatch replaces that lexical doubling. The weak-evidence gate still asks for twice `SUPPORT`.
    /// A spelled word keeps today's margin.
    pub(crate) fn support_need(&self, issue: &Issue) -> f64 {
        let weak = issue.cls == MemorizationErrorClass::WrongWord && self.changed_clarity(issue) < UNSURE;
        // The lexical doubling is the gate a manner mismatch replaces. Weak evidence still doubles.
        if issue.manner {
            return if weak { 2.0 * self.support } else { self.support };
        }
        if issue.string_path {
            let heard = self.heard_span(issue);
            let written: String = self.ref_chars(self.w_start(issue.word), self.w_end(issue.last)).into_iter().collect();
            if Self::consonant_count(&heard) <= Self::consonant_count(&written) && self.lexical.surplus_word(issue.word as usize, &heard).is_none() {
                return 2.0 * self.support;
            }
        }
        if weak { 2.0 * self.support } else { self.support }
    }

    /// Mean decoder confidence over a wrong word's decoded phonemes that differ from the written word.
    pub(crate) fn changed_clarity(&self, issue: &Issue) -> f64 {
        let (a, b) = js_slice(self.obs.len(), issue.obs_from.max(0), issue.obs_to);
        let heard = &self.obs[a..b];
        let heard_chars: Vec<char> = heard.iter().map(|p| p.p).collect();
        let changed: Vec<f64> = edit_path(&self.ref_chars(self.w_start(issue.word), self.w_end(issue.last)), &heard_chars)
            .iter()
            .filter_map(|o| match o {
                AlignmentOp::Sub { obs_at, .. } | AlignmentOp::Ins { obs_at, .. } => Some(heard[*obs_at].conf),
                _ => None,
            })
            .collect();
        if changed.is_empty() { 1.0 } else { changed.iter().fold(0.0, |a, c| a + c) / changed.len() as f64 }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Ledger
    // -----------------------------------------------------------------------------------------------------------

    pub(crate) fn clear_ledger(&mut self) {
        self.read_ayah.clear();
        self.locked_ayah.clear();
        self.settled = -1;
        self.lock_surah = -1;
        self.pending_gap = None;
        self.ledger_issues.clear();
    }

    pub(crate) fn grow_span_read(&mut self, ayah: i64, word: i64, frame_from: i64, frame_to: i64) {
        Self::grow_span(&mut self.read_ayah, ayah, word, frame_from, frame_to);
    }

    pub(crate) fn grow_span(map: &mut IndexMap<i64, AyahSpan>, ayah: i64, word: i64, frame_from: i64, frame_to: i64) {
        match map.get_mut(&ayah) {
            None => {
                map.insert(ayah, AyahSpan { word_from: word, word_to: word, frame_from, frame_to });
            }
            Some(h) => {
                h.word_from = h.word_from.min(word);
                h.word_to = h.word_to.max(word);
                h.frame_from = h.frame_from.min(frame_from);
                h.frame_to = h.frame_to.max(frame_to);
            }
        }
    }

    fn word_phones(&self, from: i64, to: i64) -> Vec<Vec<char>> {
        let mut out = Vec::new();
        let mut i = from;
        while i <= to {
            out.push(self.word_chars(i));
            i += 1;
        }
        out
    }

    fn span_frames(&self, ayah: i64) -> Option<AyahSpan> {
        self.read_ayah.get(&ayah).or_else(|| self.locked_ayah.get(&ayah)).copied()
    }

    /// Frames still needed for an open gap: the left neighbour's speech, until the skip-versus-read sum runs.
    /// Null when nothing is waiting, so the window drops frames as before.
    pub(crate) fn ledger_floor(&self) -> Option<i64> {
        let pg = self.pending_gap?;
        self.frames.as_ref()?;
        self.span_frames(pg.left).map(|s| s.frame_from)
    }

    pub(crate) fn ayah_finished(&self, ayah: i64) -> bool {
        let last = self.ayah_last[ayah as usize];
        self.locked_ayah.get(&ayah).map_or(-1, |s| s.word_to) >= last || self.read_ayah.get(&ayah).map_or(-1, |s| s.word_to) >= last
    }

    /// The tracker locked on `right` having come from `left`. Score once the right ayah is in, or the passage moves on.
    pub(crate) fn close_gap(&mut self, out: &mut Vec<CheckerEvent>, issues: &mut IndexMap<i64, Issue>, left: i64, right: i64, force: bool) {
        let Some(frames) = self.frames.as_ref() else { return };
        if frames.start_frame() < 0 || self.index.words[self.ayah_first[left as usize] as usize].surah != self.index.words[self.ayah_first[right as usize] as usize].surah {
            return;
        }
        let (fs, fe) = (frames.start_frame(), frames.end_frame());
        let right_lock = self.locked_ayah.get(&right).copied();
        let right_read = self.read_ayah.get(&right).copied();
        let word_to = right_lock.map_or(-1, |s| s.word_to).max(right_read.map_or(-1, |s| s.word_to));
        if !force && word_to < self.ayah_last[right as usize] && self.settled <= right {
            return;
        }
        if let Some(pg) = self.pending_gap {
            if pg.left == left && pg.right == right {
                self.pending_gap = None;
            }
        }
        let left_span = self.span_frames(left);
        let right_to = right_lock.map_or(0, |s| s.frame_to).max(right_read.map_or(0, |s| s.frame_to));
        let Some(left_span) = left_span else { return };
        if word_to < self.ayah_first[right as usize] || right_to <= left_span.frame_from {
            return;
        }
        if left_span.frame_from < fs || right_to > fe {
            return;
        }
        let left_to = left_span.word_to.max(self.locked_ayah.get(&left).map_or(-1, |s| s.word_to));
        let left_words = self.word_phones(self.ayah_first[left as usize].max(left_span.word_from), self.ayah_last[left as usize].min(left_to));
        let right_words = self.word_phones(self.ayah_first[right as usize], self.ayah_last[right as usize].min(word_to));
        let token_id = self.token_id.clone();
        let id_of = |p: char| token_id.get(&p).copied().unwrap_or(0);
        let mut at: i64 = 0;
        let boundary = right_lock.map(|s| s.frame_from).or(right_read.map(|s| s.frame_from)).unwrap_or(right_to);
        for i in 0..self.obs.len() {
            if self.obs[i].start < boundary {
                at = i as i64;
            }
        }
        let mut a = left + 1;
        while a < right {
            let cur_a = a;
            a += 1;
            if self.ayah_finished(cur_a) || self.ledger_done.contains(&cur_a) {
                continue;
            }
            if self.ayah_text(cur_a) == self.ayah_text(left) || self.ayah_text(cur_a) == self.ayah_text(right) {
                continue;
            }
            let n = (self.ayah_first[cur_a as usize]..=self.ayah_last[cur_a as usize]).filter(|&w| !self.w_empty(w)).count();
            if n < 3 {
                continue;
            }
            let groups = vec![left_words.clone(), self.word_phones(self.ayah_first[cur_a as usize], self.ayah_last[cur_a as usize]), right_words.clone()];
            let margin = absence_margin(self.frames.as_ref().unwrap(), &id_of, &groups, 1, left_span.frame_from, right_to);
            self.ledger_done.insert(cur_a);
            match margin {
                None => continue,
                Some(m) if m < PHRASE_SWITCH => continue,
                _ => {}
            }
            let wi = self.ayah_first[cur_a as usize];
            if self.decided.contains(&wi) || self.held_slot(wi) || self.overlaps_confirmed_skip(wi, self.ayah_last[cur_a as usize]) {
                continue;
            }
            let open_issue = self.open.get(&wi).cloned();
            if let Some(oi) = &open_issue {
                if oi.issue.cls != MemorizationErrorClass::WrongWord && oi.issue.cls != MemorizationErrorClass::OmittedWord {
                    // The seam already keyed this ayah. Remember the ayah so a later seam on the same run can be dropped.
                    if oi.issue.cls == MemorizationErrorClass::SkippedPassage {
                        self.ledger_spans.insert(wi, self.ayah_last[cur_a as usize]);
                    }
                    continue;
                }
            }
            if let Some(existing) = issues.get(&wi) {
                if existing.cls != MemorizationErrorClass::WrongWord && existing.cls != MemorizationErrorClass::OmittedWord {
                    if existing.cls == MemorizationErrorClass::SkippedPassage {
                        self.ledger_spans.insert(wi, self.ayah_last[cur_a as usize]);
                    }
                    continue;
                }
            }
            if let Some(oi) = open_issue {
                self.open.shift_remove(&wi);
                let e = self.event(&oi, CheckerState::Resolved, None);
                out.push(e);
            }
            let issue = Issue::new(MemorizationErrorClass::SkippedPassage, wi, self.ayah_last[cur_a as usize], at, at);
            self.ledger_issues.insert(wi, issue.clone());
            self.ledger_spans.insert(wi, issue.last);
            issues.insert(wi, issue);
        }
    }

    pub(crate) fn keep_ledger(&mut self, issues: &mut IndexMap<i64, Issue>) {
        let all: Vec<(i64, Issue)> = self.ledger_issues.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (wi, issue) in all {
            if self.decided.contains(&wi) || self.ayah_finished(self.ayah_of(wi)) {
                self.ledger_issues.shift_remove(&wi);
                // Confirmed skips stay. A finished ayah was read, so the skip did not stand.
                if !self.decided.contains(&wi) {
                    self.ledger_spans.shift_remove(&wi);
                }
                continue;
            }
            // A wrong or omitted word on this ayah start is the skip misfiled. The fit already chose.
            let now = issues.get(&wi);
            if now.is_none_or(|n| n.cls == MemorizationErrorClass::WrongWord || n.cls == MemorizationErrorClass::OmittedWord) {
                issues.insert(wi, issue);
            }
        }
    }

    pub(crate) fn note_lock(&mut self) {
        if self.cursor < 0 || self.obs.is_empty() {
            return;
        }
        let ayah = self.ayah_of(self.cursor);
        let surah = self.index.words[self.ayah_first[ayah as usize] as usize].surah as i64;
        let from = self.obs[(self.chunk_from as usize).min(self.obs.len() - 1)].start;
        let to = self.obs.last().unwrap().end + 1;
        Self::grow_span(&mut self.locked_ayah, ayah, self.cursor, from, to);
        if surah != self.lock_surah {
            self.settled = -1;
            self.lock_surah = surah;
            self.pending_gap = None;
        }
        if self.settled < 0 {
            if self.ayah_finished(ayah) {
                self.settled = ayah;
            }
            return;
        }
        if ayah > self.settled + 1
            && self.pending_gap.map(|p| p.right) != Some(ayah)
            && self.index.words[self.ayah_first[self.settled as usize] as usize].surah as i64 == surah
            && ayah - self.settled <= AHEAD_AYAHS + 1
        {
            self.pending_gap = Some(PendingGap { left: self.settled, right: ayah });
        }
        if self.ayah_finished(ayah) && ayah > self.settled {
            self.settled = ayah;
        }
    }

    pub(crate) fn set_window(&mut self) {
        let anchor = self.anchor.unwrap();
        let a = self.ayah_of(anchor);
        self.lo = self.w_start(self.ayah_first[(a - 1).max(0) as usize]);
        let f = self.ayah_of(anchor.max(self.furthest));
        self.hi = self.w_end(self.ayah_last[((self.ayah_last.len() as i64 - 1).min(f + AHEAD_AYAHS)) as usize]);
    }

    pub(crate) fn drop_anchor(&mut self, out: &mut Vec<CheckerEvent>) {
        // A fit that already accepted a skip has its evidence. The lock leaving is the same as the passage ending.
        let keys: Vec<i64> = self.ledger_issues.keys().copied().collect();
        for wi in keys {
            let o = self.open.get(&wi).cloned();
            self.ledger_issues.shift_remove(&wi);
            let Some(o) = o else { continue };
            self.open.shift_remove(&wi);
            self.decided.insert(wi);
            let final_state = if self.sure_of(&o) { CheckerState::Confirmed } else { CheckerState::Uncertain };
            if o.issue.cls == MemorizationErrorClass::SkippedPassage && final_state == CheckerState::Confirmed {
                self.confirmed_skips.push((o.issue.word, o.issue.last));
            }
            let e = self.event(&o, final_state, None);
            out.push(e);
        }
        self.seal_all(out);
        self.anchor = None;
        self.furthest = -1;
        let n = self.obs.len();
        if n > AFTER_DROP {
            self.obs.drain(0..n - AFTER_DROP);
        }
        self.obs_gen += 1;
        // Ayahs already read stay read, so the next lock can still close a gap this jump opened.
    }

    /// The continuation picked the other member. Slot accusations named the old copy, so they drop. Every other
    /// decision stays, and the phones stay in the window a locked step already committed: no fresh-lock `lead`, no
    /// slice of the word-1 gap. The anchor slides onto the parallel text and the next step keeps appending.
    pub(crate) fn rebase(&mut self, from: i64, to: i64, out: &mut Vec<CheckerEvent>) {
        let span = self.all_spans.iter().find(|s| s.starts.contains(&(from as usize)) && s.starts.contains(&(to as usize))).cloned();
        let Some(span) = span else { return };
        let Some(anchor) = self.anchor else { return };
        let delta = to - from;
        let end = from + span.length as i64;
        let slot_at: std::collections::HashSet<i64> = span.slots.iter().map(|&off| from + off as i64).collect();
        let keys: Vec<i64> = self.open.keys().copied().collect();
        for wi in keys {
            if wi < from || wi >= end {
                continue;
            }
            let o = self.open.get(&wi).cloned().unwrap();
            self.open.shift_remove(&wi);
            if slot_at.contains(&wi) {
                let e = self.event(&o, CheckerState::Resolved, None);
                out.push(e);
            } else {
                let moved = o.issue.word + delta;
                // The in-order word was already accused (the real skip). Close the copy's duplicate instead of reopening it.
                if self.decided.contains(&moved) {
                    self.decided.insert(o.issue.word);
                    let e = self.event(&o, CheckerState::Resolved, None);
                    out.push(e);
                } else {
                    let mut issue = o.issue.clone();
                    issue.word = moved;
                    issue.last = o.issue.last + delta;
                    let mut n = o.clone();
                    n.issue = issue;
                    self.open.insert(n.issue.word, n);
                }
            }
        }
        self.release_frozen(out, true, from, end as f64);
        let decided: Vec<i64> = self.decided.iter().copied().collect();
        for w in decided {
            if w >= from && w < end && !slot_at.contains(&w) {
                self.decided.insert(w + delta);
            }
        }
        let spans: Vec<(i64, i64)> = self.ledger_spans.iter().map(|(a, b)| (*a, *b)).collect();
        for (w, last) in spans {
            if w < from || w >= end {
                continue;
            }
            self.ledger_spans.shift_remove(&w);
            // A whole ayah sits inside the span, so the end slides with the start. A slot was the other copy.
            if !slot_at.contains(&w) {
                self.ledger_spans.insert(w + delta, last + delta);
            }
        }
        let skips = self.confirmed_skips.clone();
        for sk in skips {
            if sk.0 >= from && sk.0 < end && !slot_at.contains(&sk.0) {
                self.confirmed_skips.push((sk.0 + delta, sk.1 + delta));
            }
        }
        let mut anchor = anchor;
        if anchor >= from && anchor <= end {
            anchor += delta;
        } else if anchor < from {
            anchor = to;
        }
        if self.furthest >= from && self.furthest < end {
            self.furthest += delta;
        }
        if self.furthest < anchor {
            self.furthest = anchor;
        }
        self.anchor = Some(anchor);
        if let Some(p) = self.passage.as_mut() {
            p.from += delta;
            p.to = p.from.max(p.to + delta);
        }
        self.clear_ledger();
        // The next lock in this same batch is the continuation. Score it against the slid window, not the copy's.
        let ayah = self.ayah_of(anchor);
        self.lo = self.w_start(self.ayah_first[(ayah - 1).max(0) as usize]);
        let far = self.ayah_of(anchor.max(self.furthest));
        self.hi = self.w_end(self.ayah_last[((self.ayah_last.len() as i64 - 1).min(far + AHEAD_AYAHS)) as usize]);
    }
}
