//! `checker.ts`: `judge`, the errors the current alignment shows, and the helpers nested in it.

use indexmap::{IndexMap, IndexSet};

use super::*;
use crate::engine::fuzzy::{align_substring, collapse_held, AlignOptions};
use crate::engine::gap_decode::min_gap_frames;
use crate::engine::mushaf_marks::{proclitic_onset, waqf_marked};
use crate::engine::noisy_channel::span_log_p;
use crate::engine::parallel_phrases::PHRASE_SWITCH;
use crate::engine::seam_excision::{excised_neighbour_margins, surplus_nasal};

/// Waqf and pause marks at the edges of a heard span. They are not part of the word.
const WAQF_EDGE: [char; 7] = ['\u{6e6}', '\u{6e5}', '\u{6ba}', '\u{6fe}', '\u{687}', '\u{6dc}', '\u{619}'];
const VOWEL: [char; 7] = ['\u{64e}', '\u{64f}', '\u{650}', '\u{627}', '\u{6e6}', '\u{6e5}', '\u{6ea}'];
const RESIDUE_EXTRA: [char; 3] = ['\u{687}', '\u{6ba}', '\u{6fe}'];

pub(crate) fn strip_edge(s: &[char]) -> Vec<char> {
    let mut a = 0;
    let mut b = s.len();
    while a < b && WAQF_EDGE.contains(&s[a]) {
        a += 1;
    }
    while b > a && WAQF_EDGE.contains(&s[b - 1]) {
        b -= 1;
    }
    s[a..b].to_vec()
}

/// `collapseHeld([...s]).join("")`.
fn formed(s: &[char]) -> Vec<char> {
    collapse_held(s)
}

pub(crate) struct Judged {
    pub issues: IndexMap<i64, Issue>,
    pub lexical: Vec<Issue>,
    pub head: i64,
    pub furthest: i64,
    pub steps: Vec<Step>,
    pub right: IndexSet<i64>,
    pub bound: IndexSet<i64>,
    pub visits: Vec<Visit>,
}

struct StepEdit {
    lo: usize,
    hi: usize,
    path: Vec<Step>,
}

struct Repair {
    from: usize,
    to: usize,
    path: Vec<Step>,
}

struct FlushCtx<'a> {
    visits: &'a [Visit],
    last: &'a IndexMap<i64, Visit>,
    steps: &'a [Step],
    head: i64,
}

struct FlushOut {
    gap: Option<Issue>,
    issues: IndexMap<i64, Issue>,
    right: IndexSet<i64>,
    step_edits: Vec<StepEdit>,
}

#[derive(Default)]
struct Walk {
    cur: Option<Visit>,
    visits: Vec<Visit>,
    added: Vec<Issue>,
    block: Vec<i64>,
    /// Insertions inside the current word, with where they sit: `(at, obs)`.
    inner: Vec<(i64, i64)>,
    /// Added words found inside a visit, re-split once the visit is complete: (added index, visit index, after).
    within: Vec<(usize, usize, bool)>,
    head: i64,
}

impl Checker {
    /// `flushInner`: a long run inside a word is another word said there, before it or after it by which half it
    /// sits in.
    fn walk_flush_inner(&self, w: &mut Walk) {
        let Some(v) = w.cur.as_mut() else {
            w.inner.clear();
            return;
        };
        if w.inner.is_empty() {
            return;
        }
        if w.inner.len() as i64 >= MIN_ADDED + 1 && w.inner.iter().filter(|k| is_cons(self.obs[k.1 as usize].p)).count() >= 2 {
            let ws = self.w_start(v.word);
            let we = self.w_end(v.word);
            let after = (w.inner[0].0 - ws) as f64 >= (we - ws) as f64 / 2.0;
            let word = if after { self.next_word(v.word) } else { v.word };
            let text: String = w.inner.iter().map(|k| self.obs[k.1 as usize].p).collect();
            let mut issue = Issue::new(MemorizationErrorClass::AddedWord, word, word, w.inner[0].1, w.inner.last().unwrap().1 + 1);
            issue.observed = Some(text);
            w.added.push(issue);
            // `cur` is pushed to `visits` next, at this index.
            w.within.push((w.added.len() - 1, w.visits.len(), after));
        } else {
            for k in &w.inner {
                let c = self.ins_charge(k.0, self.obs[k.1 as usize].p, self.obs_p(k.1 - 1));
                Checker::charge(v, c);
            }
        }
        w.inner.clear();
    }

    fn walk_close(&self, w: &mut Walk) {
        self.walk_flush_inner(w);
        if let Some(v) = w.cur.take() {
            w.visits.push(v);
        }
    }

    /// `heard(v)`: the visit's heard phonemes.
    fn heard_visit(&self, v: &Visit) -> String {
        self.heard_str(v.obs_from, v.obs_to)
    }

    fn counts(&self, v: &Visit) -> bool {
        let len = self.length(v.word);
        v.consumed > 0
            && v.covered as f64 / len as f64 >= MIN_COVERAGE
            && (if self.has_consonant(v.word) { v.kept > 0 && v.consumed >= 2.min(len) } else { true })
    }

    fn complete(&self, v: &Visit) -> bool {
        v.covered == self.length(v.word) && v.obs_from >= 0 && v.step_from.is_some() && v.step_to.is_some() && self.lexical.matches(v.word as usize, &self.heard_visit(v))
    }

    fn blank_owned(&self, from: i64, to: i64) -> bool {
        match &self.frames {
            Some(frames) if frames.start_frame() >= 0 && from >= frames.start_frame() && to <= frames.end_frame() => {
                let owns = 0.5f64.ln();
                for f in from..to {
                    if frames.row(f)[0] < owns {
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    }

    fn argmax(&self, frame: i64) -> usize {
        let row = self.frames.as_ref().unwrap().row(frame);
        let mut best = 0;
        for i in 1..row.len() {
            if row[i] > row[best] {
                best = i;
            }
        }
        best
    }

    /// The silence after `prev`, starting once that token's class is no longer the argmax.
    fn run_end_pause(&self, prev: i64) -> bool {
        if self.frame_ms <= 0.0 || prev < 0 || prev + 1 >= self.obs.len() as i64 {
            return false;
        }
        let mut a = self.obs[prev as usize].end + 1;
        let b = self.obs[prev as usize + 1].start;
        if let Some(frames) = &self.frames {
            if frames.start_frame() >= 0 && a >= frames.start_frame() && b <= frames.end_frame() {
                if let Some(id) = self.token(self.obs[prev as usize].p) {
                    while a < b && self.argmax(a) == id {
                        a += 1;
                    }
                }
            }
        }
        b - a >= min_gap_frames(self.frame_ms) && self.blank_owned(a, b)
    }

    fn iso_form(&self, wi: i64) -> Vec<char> {
        self.index.isolated_word_forms.get(wi as usize).cloned().unwrap_or_default()
    }

    fn pausal_visit(&self, v: &Visit) -> bool {
        let iso = self.iso_form(v.word);
        if iso.is_empty() || v.obs_from < 0 || v.obs_to <= v.obs_from || v.step_from.is_none() || v.step_to.is_none() {
            return false;
        }
        let heard: Vec<char> = self.heard_chars(v.obs_from, v.obs_to);
        formed(&heard) == formed(&iso) || formed(&strip_edge(&heard)) == formed(&strip_edge(&iso))
    }

    fn residue_clear(&self, at: i64) -> bool {
        let Some(frames) = &self.frames else { return true };
        if frames.start_frame() < 0 {
            return true;
        }
        let a = self.obs[at as usize].start;
        let b = self.obs[at as usize].end + 1;
        if a < frames.start_frame() || b > frames.end_frame() {
            return true;
        }
        for f in a..b {
            let id = self.argmax(f);
            if id != 0 {
                if let Some(&t) = self.index.tokens.get_index(id - 1) {
                    if is_cons(t) || RESIDUE_EXTRA.contains(&t) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Obs index where the stem (and its proclitic vowel, if heard) begins. Phones before that in the visit were
    /// glued on from the surplus. Null when the visit is not this word minus its proclitic.
    fn proclitic_cut(&self, v: &Visit) -> Option<i64> {
        if !proclitic_onset(v.word) || v.obs_from < 0 || v.obs_to <= v.obs_from || v.step_from.is_none() || v.step_to.is_none() {
            return None;
        }
        let heard_raw = self.heard_chars(v.obs_from, v.obs_to);
        let mut tails: Vec<Vec<char>> = Vec::new();
        for full in [self.word_chars(v.word), self.iso_form(v.word)] {
            if !full.is_empty() && "وفبكل".contains(full[0]) && formed(&heard_raw) != formed(&full) {
                tails.push(full[1..].to_vec());
            }
        }
        for tail in &tails {
            let first_is_vowel = tail.first().is_some_and(|c| VOWEL.contains(c));
            let stem: &[char] = if first_is_vowel { &tail[1..] } else { tail };
            let want_tail = formed(tail);
            let want_stem = formed(stem);
            if want_stem.is_empty() {
                continue;
            }
            for i in 0..heard_raw.len() {
                let suf = formed(&heard_raw[i..]);
                if suf != want_tail && suf != want_stem {
                    continue;
                }
                let keeps_vowel = suf == want_tail && first_is_vowel;
                if keeps_vowel && !self.residue_clear(v.obs_from + i as i64) {
                    return None;
                }
                return Some(v.obs_from + i as i64);
            }
        }
        None
    }

    fn phrase_span(&self, s: &[char]) -> bool {
        self.phrases.iter().any(|p| {
            if (p.len() as f64 - s.len() as f64).abs() > (p.len() as f64 * 0.6).ceil() + 4.0 {
                return false;
            }
            let hit = align_substring(s, 0, s.len(), p, |_| true, &AlignOptions::default());
            match hit {
                Some(h) => h.start == 0 && h.end as i64 >= s.len() as i64 - 1 && h.cost / UNIT / p.len() as f64 <= PHRASE_MAX_COST,
                None => false,
            }
        })
    }

    /// Manner of the last consonant run after waqf tails are stripped. Null when no consonant remains.
    pub(crate) fn last_manner(&self, phones: &[char]) -> Option<Manner> {
        let bare = strip_edge(phones);
        for i in (0..bare.len()).rev() {
            if let Some(m) = manner_of(bare[i]) {
                return Some(m);
            }
        }
        None
    }

    /// The isolated pausal form's final consonant. Connected text when the index has no pause form.
    fn pausal_manner(&self, wi: i64) -> Option<Manner> {
        let iso = self.iso_form(wi);
        let chars = if iso.is_empty() { self.word_chars(wi) } else { iso };
        self.last_manner(&chars)
    }

    /// Phones from the previous word's last in-order visit up to the first labelled pause. A gap inside that previous
    /// word is already before `start`.
    fn closing_slot(&self, visits: &[Visit], wi: i64, fallback_from: i64) -> Option<(i64, i64)> {
        if self.ayah_last[self.ayah_of(wi) as usize] != wi {
            return None;
        }
        let ayah = self.ayah_of(wi);
        let prev = self.prev_word(wi);
        let mut anchored: i64 = -1;
        for v in visits {
            if v.word != prev || v.obs_from < 0 || v.obs_to <= anchored {
                continue;
            }
            // A repeat after a later word is not the in-order visit.
            if visits.iter().any(|u| u.obs_from >= 0 && u.word > prev && u.obs_to > 0 && u.obs_to <= v.obs_from) {
                continue;
            }
            anchored = v.obs_to;
        }
        let start = if anchored >= 0 { anchored } else { fallback_from };
        if start < 0 || start > self.obs.len() as i64 {
            return None;
        }
        let mut limit = self.obs.len() as i64;
        for v in visits {
            if v.obs_from < start || self.ayah_of(v.word) == ayah {
                continue;
            }
            if v.obs_from < limit {
                limit = v.obs_from;
            }
        }
        if limit <= start {
            return None;
        }
        // The first labelled pause after the previous word. Speech before it is the slot; a pause earlier than that
        // word is already outside `start`. Unowned phones after the pause (the next ayah's onset, not yet a visit)
        // stay out.
        let mut to: i64 = -1;
        for i in start..limit {
            if PAUSE_TOKEN.contains(&self.obs[i as usize].p) {
                to = i;
                break;
            }
            if i + 1 < self.obs.len() as i64 && self.run_end_pause(i) {
                to = i + 1;
                break;
            }
        }
        if to > start { Some((start, to)) } else { None }
    }

    fn slot_text(&self, from: i64, to: i64) -> Vec<char> {
        let (a, b) = js_slice(self.obs.len(), from, to);
        self.obs[a..b].iter().filter(|p| !p.junk && !PAUSE_TOKEN.contains(&p.p)).map(|p| p.p).collect()
    }

    fn manner_contradicts(&self, wi: i64, phones: &[char]) -> bool {
        let heard = self.last_manner(phones);
        let written = self.pausal_manner(wi);
        matches!((heard, written), (Some(h), Some(w)) if h != w)
    }

    fn insertion_key_for(&self, w1: i64, said: &str, from: i64, to: i64) -> String {
        Checker::insertion_key(&self.to_ref(w1), said, from, to)
    }

    /// A word's `slide`d placements of an omission, shifted toward the neighbours of an alignment gap.
    fn slide(&self, gap: &Issue, after: Option<&Visit>, last: &IndexMap<i64, Visit>, mt: &dyn Fn(i64, i64) -> bool) -> Vec<Issue> {
        let mut out: Vec<Issue> = Vec::new();
        let mut r: Issue = gap.clone();
        let mut v: Option<&Visit> = after;
        while let Some(vv) = v {
            if !(self.next_word(r.last) == vv.word && mt(r.word, vv.word)) {
                break;
            }
            let mut n = r.clone();
            n.word = self.next_word(r.word);
            n.last = vv.word;
            n.obs_from = vv.obs_to;
            n.obs_to = vv.obs_to;
            r = n;
            out.push(r.clone());
            v = last.get(&self.next_word(vv.word));
        }
        let mut l: Issue = gap.clone();
        let mut v: Option<&Visit> = last.get(&self.prev_word(l.word));
        while let Some(vv) = v {
            if !mt(vv.word, l.last) {
                break;
            }
            let mut n = l.clone();
            n.word = vv.word;
            n.last = self.prev_word(l.last);
            n.obs_from = vv.obs_from;
            n.obs_to = vv.obs_from;
            l = n;
            out.push(l.clone());
            v = last.get(&self.prev_word(vv.word));
        }
        out
    }

    fn on_start(&self, i: &Issue) -> bool {
        self.ayah_first[self.ayah_of(i.word) as usize] == i.word
    }

    fn alike(&self, a: i64, b: i64) -> bool {
        let x: Vec<char> = self.skeleton(a).chars().collect();
        let y: Vec<char> = self.skeleton(b).chars().collect();
        if x.is_empty() || y.is_empty() || x == y {
            return false;
        }
        let (longer, shorter) = if x.len() >= y.len() { (&x, &y) } else { (&y, &x) };
        longer.len() == shorter.len() + 1 && longer.ends_with(shorter)
    }

    fn anchored_at(&self, visits: &[Visit], i: &Issue) -> bool {
        let at = i.obs_from;
        if at > 0 && at < self.obs.len() as i64 && self.frame_ms > 0.0 {
            let a = self.obs[at as usize - 1].end + 1;
            let b = self.obs[at as usize].start;
            if b - a >= min_gap_frames(self.frame_ms) && self.blank_owned(a, b) {
                return true;
            }
        }
        visits.iter().any(|v| v.consumed > 0 && v.obs_from >= 0 && (v.covered as f64 / self.length(v.word) as f64) < MIN_COVERAGE && v.obs_from <= at && at <= v.obs_to)
    }

    fn flush_gap(&self, cx: &FlushCtx, out: &mut FlushOut, after: Option<&Visit>) {
        let Some(mut gap) = out.gap.take() else { return };
        // Evidence inside the gap means the words were said, differently: a wrong word, not an omission. Phrase marks
        // don't count against that, a garbled word can look like "amin".
        let said: &[Heard] = match after {
            Some(a) => {
                let (s, e) = js_slice(self.obs.len(), gap.obs_from, a.obs_from);
                &self.obs[s..e]
            }
            None => &[],
        };
        let expected = (self.w_end(gap.last) - self.w_start(gap.word)) as f64;
        if said.len() as f64 >= js::max(MIN_ADDED as f64, expected / 2.0) && said.iter().any(|p| is_cons(p.p)) {
            if self.wrong(&self.score_gap(gap.word, gap.last, said), Some(gap.last)) {
                let mut i = gap.clone();
                i.cls = MemorizationErrorClass::WrongWord;
                i.obs_to = after.unwrap().obs_from;
                i.observed = Some(said.iter().map(|p| p.p).collect());
                i.string_path = true;
                out.issues.insert(gap.word, i);
            }
            return;
        }
        // Words past the head may still be coming: a gap is an omission once the reciter is past it, or already suspected.
        let was = self.open.get(&gap.word).map(|o| o.issue.cls);
        if !(gap.last < cx.head || was == Some(MemorizationErrorClass::OmittedWord) || was == Some(MemorizationErrorClass::SkippedPassage)) {
            return;
        }
        // One heard stretch, two adjacent words, the outer neighbour already accepted. The alignment kept the
        // stretch on the word its hand costs prefer. Rank the two survivors by the listener channel instead,
        // and move the omission onto the other word when that survivor explains the stretch. The omission
        // count does not change. A tie, or an empty channel, leaves the alignment's placement.
        if self.rank_omission && gap.word == gap.last && after.is_some() && said.is_empty() && !out.issues.contains_key(&self.prev_word(gap.word)) {
            let after = after.unwrap();
            let y = gap.word;
            let x = self.prev_word(y);
            let left = self.prev_word(x);
            let seg = cx.last.get(&x);
            let left_v = cx.last.get(&left);
            if let (Some(seg), Some(left_v)) = (seg, left_v) {
                if self.ayah_of(x) == self.ayah_of(y)
                    && out.right.contains(&x)
                    && seg.obs_to == gap.obs_from
                    && seg.obs_from >= 0
                    && seg.step_from.is_some()
                    && seg.step_to.is_some()
                    && out.right.contains(&left)
                    && left_v.obs_to >= 0
                    && after.word == self.next_word(y)
                {
                    let from = left_v.obs_to;
                    let to = seg.obs_to;
                    // More phones than the two words is other speech, not one segment shared by them.
                    let budget = self.length(x) + self.length(y);
                    let heard: Vec<char> = if to > from && to - from <= budget {
                        let (s, e) = js_slice(self.obs.len(), from, to);
                        collapse_held(&self.obs[s..e].iter().filter(|p| !p.junk).map(|p| p.p).collect::<Vec<_>>())
                    } else {
                        Vec::new()
                    };
                    let written = |wi: i64| collapse_held(&self.word_chars(wi));
                    if !heard.is_empty() && span_log_p(&heard, &written(y), &self.omission_channel) > span_log_p(&heard, &written(x), &self.omission_channel) {
                        let mut dels: Vec<Step> = Vec::new();
                        for k in self.w_start(x)..self.w_end(x) {
                            dels.push(Step::Del { ref_: k });
                        }
                        let mut lo = seg.step_from.unwrap() as usize;
                        let mut hi = seg.step_to.unwrap() as usize;
                        for (k, s) in cx.steps.iter().enumerate() {
                            let o = match s {
                                Step::Diag { obs, .. } | Step::Ins { obs, .. } | Step::Lead { obs } => *obs,
                                _ => -1,
                            };
                            let at = s.ref_at();
                            let w = if at >= 0 { self.word_at(at) } else { -1 };
                            if (o >= from && o < to) || w == x || w == y {
                                lo = lo.min(k);
                                hi = hi.max(k + 1);
                            }
                        }
                        if hi < cx.steps.len() && cx.steps[hi] == Step::Jump {
                            let mut k = hi + 1;
                            while k < cx.steps.len() && matches!(cx.steps[k], Step::Jump | Step::Lead { .. }) {
                                k += 1;
                            }
                            let at = match cx.steps.get(k) {
                                Some(s @ (Step::Diag { .. } | Step::Del { .. } | Step::Ins { .. })) => s.ref_at(),
                                _ => -1,
                            };
                            if at >= 0 && self.word_at(at) == after.word {
                                hi += 1;
                            }
                        }
                        let mut path = dels;
                        path.extend(self.charge_align(y, from, to));
                        out.step_edits.push(StepEdit { lo, hi, path });
                        out.right.shift_remove(&x);
                        out.issues.insert(x, Issue::new(MemorizationErrorClass::OmittedWord, x, x, from, from));
                        return;
                    }
                }
            }
        }
        // A word either side of a skip can recur on the other side (برب الناس [ملك الناس] إله الناس), so the
        // alignment can place the gap a word off. Of the equal placements, take the one on an ayah's start: reciters
        // skip ayahs. A look-alike ending (one leading consonant, the article heard erased) is the same slide, but only
        // when that jump sits on a blank run the pause test already labels, or on a cut-off visit. Nothing anchored:
        // the lexical placement stands, so a skip is never created or removed.
        if !self.on_start(&gap) {
            let today = self
                .slide(&gap, after, cx.last, &|a, b| self.skeleton(a) == self.skeleton(b))
                .into_iter()
                .find(|i| self.on_start(i))
                .unwrap_or_else(|| gap.clone());
            let pause_seam = if self.on_start(&today) {
                None
            } else {
                self.slide(&gap, after, cx.last, &|a, b| self.alike(a, b)).into_iter().find(|i| self.on_start(i) && self.anchored_at(cx.visits, i))
            };
            gap = pause_seam.unwrap_or(today);
        }
        let n = (gap.word..=gap.last).filter(|&x| !self.w_empty(x)).count();
        gap.cls = if n >= 3 { MemorizationErrorClass::SkippedPassage } else { MemorizationErrorClass::OmittedWord };
        out.issues.insert(gap.word, gap);
    }

    /// The errors the current alignment shows, by word; and where it stands. `bound` is the words a counting visit holds.
    pub(crate) fn judge(&mut self, mut steps: Vec<Step>, recover_additions: bool) -> Option<Judged> {
        let mut w = Walk { head: -1, ..Default::default() };
        for step_at in 0..steps.len() {
            let s = steps[step_at];
            match s {
                Step::Jump => {
                    self.walk_close(&mut w);
                    w.block.clear();
                    continue;
                }
                Step::Lead { .. } => continue,
                Step::Ins { at, obs: o } => {
                    let inside = match &w.cur {
                        Some(c) => !self.word_starts.contains(&at) && at > self.w_start(c.word) && at < self.w_end(c.word),
                        None => false,
                    };
                    if self.obs[o as usize].junk {
                        continue;
                    }
                    if inside {
                        w.inner.push((at, o));
                        let c = w.cur.as_mut().unwrap();
                        c.obs_to = o + 1;
                        c.step_to = Some(step_at as i64 + 1);
                    } else if w.cur.is_some() || !w.visits.is_empty() {
                        w.block.push(o);
                    }
                    continue;
                }
                Step::Diag { ref_, .. } | Step::Del { ref_ } => {
                    let wi = self.word_at(ref_);
                    if w.cur.as_ref().is_none_or(|c| c.word != wi) {
                        let prev_word = w.cur.as_ref().map(|c| c.word);
                        self.walk_close(&mut w);
                        // Only between two consecutive words of one run: elsewhere an insertion is junk around a jump or the lock edge.
                        if w.block.len() as i64 >= MIN_ADDED
                            && w.block.iter().filter(|&&k| is_cons(self.obs[k as usize].p)).count() >= 2
                            && prev_word.is_some_and(|p| self.next_word(p) == wi)
                        {
                            let text: String = w.block.iter().map(|&k| self.obs[k as usize].p).collect();
                            let mut issue = Issue::new(MemorizationErrorClass::AddedWord, wi, wi, w.block[0], *w.block.last().unwrap() + 1);
                            issue.observed = Some(text);
                            w.added.push(issue);
                        }
                        w.block.clear();
                        let obs_from = if let Step::Diag { obs, .. } = s { obs } else { -1 };
                        w.cur = Some(Visit { word: wi, covered: 0, consumed: 0, cost: 0.0, hard: 0.0, kept: 0, obs_from, obs_to: -1, step_from: Some(step_at as i64), step_to: None });
                    }
                    self.walk_flush_inner(&mut w);
                    let v = w.cur.as_mut().unwrap();
                    v.step_to = Some(step_at as i64 + 1);
                    v.covered += 1;
                    if let Step::Diag { ref_, obs: o } = s {
                        if v.obs_from < 0 {
                            v.obs_from = o;
                        }
                        v.obs_to = o + 1;
                        v.consumed += 1;
                        let c = Checker::sub_charge(self.ref_[ref_ as usize], self.obs[o as usize].p);
                        Checker::charge(v, c);
                        if Some(self.obs[o as usize].p) == self.rc(ref_) && is_cons(self.ref_[ref_ as usize]) {
                            v.kept += 1;
                        }
                        w.head = wi;
                    } else {
                        let c = self.del_charge(ref_);
                        Checker::charge(v, c);
                    }
                }
            }
        }
        self.walk_close(&mut w);
        let Walk { visits, mut added, within, head, .. } = w;
        for (ai, vi, after) in within {
            let v = visits[vi].clone();
            let mut issue = added[ai].clone();
            self.resplit(&mut issue, &v, after);
            added[ai] = issue;
        }

        let length = |this: &Checker, wi: i64| this.length(wi);
        let anchor = self.anchor.unwrap();
        // Each word's last counting visit, and whether any counting visit got it right.
        let mut last: IndexMap<i64, Visit> = IndexMap::new();
        let mut right: IndexSet<i64> = IndexSet::new();
        for v in &visits {
            if !self.counts(v) || v.word < anchor {
                continue;
            }
            last.insert(v.word, v.clone());
            if !self.wrong(v, None) {
                right.insert(v.word);
            }
        }
        for v in &visits {
            if !self.counts(v) || self.wrong(v, None) || v.word < anchor || v.obs_from < 0 || v.obs_to <= v.obs_from {
                continue;
            }
            let (ayah, word, a, b) = (self.ayah_of(v.word), v.word, self.obs[v.obs_from as usize].start, self.obs[v.obs_to as usize - 1].end + 1);
            self.grow_span_read(ayah, word, a, b);
        }
        if recover_additions {
            // Use whole-word pronunciations here: a cheap one-consonant substitution is tolerated by the
            // ordinary checker, but cannot prove that an intervening word was actually repeated.
            let original: Vec<Visit> = visits.iter().filter(|v| self.counts(v) && !self.wrong(v, None)).cloned().collect();
            let intact: Vec<Visit> = original.iter().filter(|v| self.lexical.matches(v.word as usize, &self.heard_visit(v))).cloned().collect();
            let mut repairs: Vec<Repair> = Vec::new();
            let weight = |this: &Checker, wi: i64| this.word_chars(wi).iter().fold(0.0, |n, &p| n + if is_cons(p) { UNIT } else { SOFT });
            // Preserve the existing repairs first; stricter extra candidates cannot replace their evidence.
            let mut pairs: Vec<(Visit, Visit, bool)> = Vec::new();
            for i in 1..original.len() {
                pairs.push((original[i - 1].clone(), original[i].clone(), false));
            }
            for i in 1..intact.len() {
                pairs.push((intact[i - 1].clone(), intact[i].clone(), true));
                // An isolated forward detour cannot be a repeat of earlier speech. Backward detours
                // remain protected, as do multiword excursions and attempts at either neighbor.
                if i >= 2 {
                    let (left, detour, right) = (&intact[i - 2], &intact[i - 1], &intact[i]);
                    if self.next_word(left.word) == right.word
                        && detour.word > self.next_word(right.word)
                        && !visits.iter().any(|v| v.word == detour.word && v.obs_to <= left.obs_from && v.obs_from >= 0 && self.lexical.matches(v.word as usize, &self.heard_visit(v)))
                    {
                        pairs.push((left.clone(), right.clone(), true));
                    }
                }
            }
            for (left, right, strict) in &pairs {
                let strict = *strict;
                if self.next_word(left.word) != right.word || left.obs_to > right.obs_from || left.step_from.is_none() || right.step_to.is_none() {
                    continue;
                }
                let (lsf, rst) = (left.step_from.unwrap() as usize, right.step_to.unwrap() as usize);
                if repairs.iter().any(|r| lsf < r.to && rst > r.from) {
                    continue;
                }
                // New segmentation candidates must establish an addition while its following word
                // is still current or just completed. Later realignment cannot open a stale warning;
                // an already suspected addition keeps its evidence until confirmation.
                if strict
                    && self.open.get(&right.word).map(|o| o.issue.cls) != Some(MemorizationErrorClass::AddedWord)
                    && intact.iter().filter(|v| v.obs_from >= right.obs_to).count() > 1
                {
                    continue;
                }
                // A tolerated repeat of the preceding word stays a repeat even if its pronunciation
                // is not an exact lexical form. Only the new strict candidates need this protection.
                if strict && visits.iter().any(|v| v.word == left.word && v.obs_from >= left.obs_to && v.obs_to <= right.obs_from && self.counts(v) && !self.wrong(v, None)) {
                    continue;
                }
                // A wrong attempt at the following word, then that word read correctly, is a self-correction.
                if self.open.get(&right.word).map(|o| o.issue.cls) == Some(MemorizationErrorClass::WrongWord) || visits.iter().any(|v| v.word == right.word && v.obs_from >= left.obs_to && v.obs_from < right.obs_from) {
                    continue;
                }
                if added.iter().any(|a| a.word == right.word && a.obs_from >= left.obs_from && a.obs_to <= right.obs_to) {
                    continue;
                }
                let (from, to) = (left.obs_from, right.obs_to);
                // A visit can start with deletions and insertions before its first diagonal match. Its obsFrom then
                // excludes that leading evidence; only replace a path whose observed indices are covered exactly.
                let represented: Vec<i64> = steps[lsf.min(steps.len())..rst.min(steps.len())].iter().filter_map(|s| s.obs()).collect();
                if represented.len() as i64 != to - from || represented.iter().enumerate().any(|(j, &oi)| oi != from + j as i64) {
                    continue;
                }
                let (hs, he) = js_slice(self.obs.len(), from, to);
                let heard = &self.obs[hs..he];
                if heard.iter().any(|p| p.junk) {
                    continue;
                }
                let phones: Vec<char> = heard.iter().map(|p| p.p).collect();
                let n = phones.len();
                let left_length = self.length(left.word);
                let right_length = self.length(right.word);
                if (n as i64) < left_length + right_length + MIN_ADDED {
                    continue;
                }
                let left_now: Vec<char> = phones[..((left.obs_to - from) as usize).min(n)].to_vec();
                let mut right_now: Vec<char> = phones[((right.obs_from - from) as usize).min(n)..].to_vec();
                right_now.reverse();
                let left_limit = js::min(WRONG * weight(self, left.word), self.edge_fit(left.word, &left_now, true, true)[left_now.len()]);
                let right_limit = js::min(WRONG * weight(self, right.word), self.edge_fit(right.word, &right_now, false, true)[right_now.len()]);
                let l = self.edge_fit(left.word, &phones, true, true);
                let mut rev: Vec<char> = phones.clone();
                rev.reverse();
                let r = self.edge_fit(right.word, &rev, false, true);
                let mut joined = f64::INFINITY;
                for a in 0..=n {
                    joined = js::min(joined, l[a] + r[n - a]);
                }
                let mut consonants: Vec<i64> = vec![0];
                for &p in &phones {
                    let prev = *consonants.last().unwrap();
                    consonants.push(prev + is_cons(p) as i64);
                }
                let mut best: Option<(usize, usize, f64)> = None;
                let mut a = 1usize;
                while a + (MIN_ADDED as usize) < n {
                    if l[a] > left_limit {
                        a += 1;
                        continue;
                    }
                    let mut b = a + MIN_ADDED as usize;
                    while b < n {
                        if consonants[b] - consonants[a] < 2 || r[n - b] > right_limit {
                            b += 1;
                            continue;
                        }
                        let cost = l[a] + r[n - b];
                        if joined - cost < MIN_HARD as f64 * UNIT {
                            b += 1;
                            continue;
                        }
                        let better = match best {
                            None => true,
                            Some((ba, bb, bc)) => cost < bc || (cost == bc && b - a < bb - ba),
                        };
                        if better {
                            best = Some((a, b, cost));
                        }
                        b += 1;
                    }
                    a += 1;
                }
                let Some((ba, bb, _)) = best else { continue };
                let distinct: std::collections::HashSet<char> = phones[ba..bb].iter().copied().filter(|&p| is_cons(p)).collect();
                if distinct.len() < 2 {
                    continue;
                }
                let a = from + ba as i64;
                let b = from + bb as i64;
                let insertion: Vec<Step> = (0..(b - a)).map(|j| Step::Ins { at: self.w_start(right.word), obs: a + j }).collect();
                let mut path = self.word_steps(left.word, from, a);
                path.extend(insertion);
                path.extend(self.word_steps(right.word, b, to));
                repairs.push(Repair { from: lsf, to: rst, path });
            }
            if !repairs.is_empty() {
                let mut repaired = steps.clone();
                repairs.sort_by(|a, b| b.from.cmp(&a.from));
                for r in repairs {
                    repaired.splice(r.from..r.to, r.path);
                }
                return self.judge(repaired, false);
            }
        }
        let seen: Vec<i64> = last.keys().copied().collect();
        if seen.is_empty() {
            return None;
        }
        // The lock span's first word can be a cut-off tail or leading junk: span edges are only good to a word.
        let first = *seen.iter().min().unwrap() + if self.from_lock { 1 } else { 0 };
        // A wrong visit far ahead can be junk aligned to a short word; only correct visits show how far the reciter got.
        let reached = seen.iter().filter(|&&wi| right.contains(&wi)).fold(first, |m, &wi| m.max(wi));
        let mut out = FlushOut { gap: None, issues: IndexMap::new(), right, step_edits: Vec::new() };
        {
            let cx = FlushCtx { visits: &visits, last: &last, steps: &steps, head };
            let top = *seen.iter().max().unwrap();
            let mut wi = first;
            while wi <= top {
                if length(self, wi) == 0 {
                    wi += 1;
                    continue;
                }
                let v = last.get(&wi);
                match v {
                    None => {
                        // The phonemes either side of the gap: the last one before it in the evidence is where the skip happened.
                        let before = last.values().filter(|x| x.word < wi).fold(0, |a, x| a.max(x.obs_to));
                        match out.gap.as_mut() {
                            Some(g) => g.last = wi,
                            None => out.gap = Some(Issue::new(MemorizationErrorClass::OmittedWord, wi, wi, before, before)),
                        }
                        wi += 1;
                        continue;
                    }
                    Some(v) => {
                        self.flush_gap(&cx, &mut out, Some(v));
                        // The word being recited is judged only once it reaches the word's end: before that it may still come right.
                        if wi == head && v.covered < length(self, wi) {
                            wi += 1;
                            continue;
                        }
                        // Once recited right, a later wrong visit is a repeat that went astray; a wrong one then a right one is a correction.
                        if !out.right.contains(&wi) {
                            let mut i = Issue::new(MemorizationErrorClass::WrongWord, wi, wi, v.obs_from, v.obs_to);
                            i.observed = Some(self.heard_str(v.obs_from, v.obs_to));
                            i.string_path = true;
                            out.issues.insert(wi, i);
                        }
                    }
                }
                wi += 1;
            }
            self.flush_gap(&cx, &mut out, None);
        }
        let FlushOut { issues, right, step_edits, .. } = out;
        let mut issues = issues;
        let mut right = right;
        let mut step_edits = step_edits;
        for a in &added {
            if a.word >= first && !issues.contains_key(&a.word) {
                issues.insert(a.word, a.clone());
            }
        }
        let mut candidates: Vec<Issue> = Vec::new();
        let intact: Vec<Visit> = visits.iter().filter(|v| self.counts(v) && !self.wrong(v, None) && self.complete(v)).cloned().collect();
        for i in 1..intact.len() {
            let (left, right_v) = (&intact[i - 1], &intact[i]);
            let wi = self.next_word(left.word);
            if wi < first || self.next_word(wi) != right_v.word || left.obs_to >= right_v.obs_from || issues.contains_key(&wi) {
                continue;
            }
            // Equal sounds straddling a boundary admit another split, especially madd and ghunna.
            if [left.obs_to, right_v.obs_from].iter().any(|&at| self.obs_p(at - 1) == self.obs_p(at)) {
                continue;
            }
            // A genuinely correct visit elsewhere protects repeats and self-corrections. The old soft `right` set alone
            // cannot establish that: it includes the consonant changes this separate candidate path is meant to catch.
            if visits.iter().any(|v| v.word == wi && self.complete(v)) {
                continue;
            }
            if added.iter().any(|a| a.obs_from < right_v.obs_to && a.obs_to > left.obs_from) {
                continue;
            }
            let (lsf, rst) = (left.step_from.unwrap() as usize, right_v.step_to.unwrap() as usize);
            let path = &steps[lsf.min(steps.len())..rst.min(steps.len())];
            if path.iter().any(|s| match s {
                Step::Jump | Step::Lead { .. } => true,
                Step::Diag { ref_, .. } | Step::Del { ref_ } => self.word_at(*ref_) < left.word || self.word_at(*ref_) > right_v.word,
                _ => false,
            }) {
                continue;
            }
            let represented: Vec<i64> = path.iter().filter_map(|s| s.obs()).collect();
            if represented.len() as i64 != right_v.obs_to - left.obs_from || represented.iter().enumerate().any(|(j, &oi)| oi != left.obs_from + j as i64) {
                continue;
            }
            let (hs, he) = js_slice(self.obs.len(), left.obs_from, right_v.obs_to);
            if self.obs[hs..he].iter().any(|p| p.junk) {
                continue;
            }
            let observed = self.heard_str(left.obs_to, right_v.obs_from);
            let before = if self.ayah_of(left.word) == self.ayah_of(wi) { Some(self.heard_visit(left)) } else { None };
            let after = if self.ayah_of(right_v.word) == self.ayah_of(wi) { Some(self.heard_visit(right_v)) } else { None };
            let ctx = crate::engine::checker_lexical::AlternativeContext { before: before.as_deref(), after: after.as_deref() };
            if self.lexical.alternative(wi as usize, &observed, Some(ctx)) {
                let mut c = Issue::new(MemorizationErrorClass::WrongWord, wi, wi, left.obs_to, right_v.obs_from);
                c.observed = Some(observed);
                c.support_range = Some((left.obs_from, right_v.obs_to));
                candidates.push(c);
            }
        }
        // A pronoun or dual ending rides in the tail, where a pause or a held vowel is cheap and no consonant was
        // substituted. The insertion gap before the next visited word supplies the complete heard form.
        let settled: Vec<usize> = (0..visits.len())
            .filter(|&k| {
                let v = &visits[k];
                self.counts(v) && !self.wrong(v, None) && v.word >= first && v.obs_from >= 0 && v.step_from.is_some() && v.step_to.is_some()
            })
            .collect();
        for si in 0..settled.len().saturating_sub(1) {
            let (left, right_v) = (&visits[settled[si]], &visits[settled[si + 1]]);
            if self.next_word(left.word) != right_v.word || left.obs_to > right_v.obs_from || right_v.step_from.unwrap() < left.step_to.unwrap() {
                continue;
            }
            if issues.contains_key(&left.word) {
                continue;
            }
            // Another visit that is this word keeps a repeat or a self-correction. The tail may sit past the last matched
            // phone, so this visit's own slice can still be the written form.
            if settled.iter().any(|&k| k != settled[si] && visits[k].word == left.word && self.lexical.matches(visits[k].word as usize, &self.heard_visit(&visits[k]))) {
                continue;
            }
            let (a, b) = (left.step_to.unwrap() as usize, right_v.step_from.unwrap() as usize);
            let between = &steps[a.min(steps.len())..b.min(steps.len()).max(a.min(steps.len()))];
            if between.iter().any(|s| !matches!(s, Step::Ins { .. })) {
                continue;
            }
            let gap_obs: Vec<i64> = between.iter().filter_map(|s| s.obs()).collect();
            if gap_obs.len() as i64 != right_v.obs_from - left.obs_to || gap_obs.iter().enumerate().any(|(j, &oi)| oi != left.obs_to + j as i64) {
                continue;
            }
            let (hs, he) = js_slice(self.obs.len(), left.obs_from, right_v.obs_from);
            if self.obs[hs..he].iter().any(|p| p.junk) {
                continue;
            }
            if added.iter().any(|a| a.obs_from < right_v.obs_from && a.obs_to > left.obs_from) {
                continue;
            }
            let observed = self.heard_str(left.obs_from, right_v.obs_from);
            let ending = self.lexical.ending(left.word as usize, &observed);
            // An observed suffix has decoded consonant frames whose confidence and posteriors can corroborate it. A missing
            // suffix has no such local anchor; the ordinary omission path remains responsible for that evidence.
            if !ending.is_some_and(|e| e.observed_consonant) {
                continue;
            }
            let mut c = Issue::new(MemorizationErrorClass::WrongWord, left.word, left.word, left.obs_from, right_v.obs_from);
            c.observed = Some(observed);
            c.word_local = true;
            candidates.push(c);
        }
        // The other direction: the ending consonant was not said. A jump to the next word is cheaper than deleting it,
        // and held-sound tolerance can lend that word's onset to the suffix, so the two words are fit as one span.
        for si in 0..settled.len().saturating_sub(1) {
            let (left, right_v) = (&visits[settled[si]], &visits[settled[si + 1]]);
            if self.next_word(left.word) != right_v.word || left.obs_to > right_v.obs_from || right_v.step_from.unwrap() < left.step_to.unwrap() {
                continue;
            }
            if issues.contains_key(&left.word) || candidates.iter().any(|c| c.word == left.word) {
                continue;
            }
            if settled.iter().any(|&k| k != settled[si] && visits[k].word == left.word && self.lexical.matches(visits[k].word as usize, &self.heard_visit(&visits[k]))) {
                continue;
            }
            let alts = self.lexical.dropped_suffixes(left.word as usize);
            if alts.is_empty() {
                continue;
            }
            let (from, to) = (left.obs_from, right_v.obs_to);
            let (hs, he) = js_slice(self.obs.len(), from, to);
            if to <= from || self.obs[hs..he].iter().any(|p| p.junk) {
                continue;
            }
            if visits.iter().enumerate().any(|(k, v)| k != settled[si] && k != settled[si + 1] && v.obs_from < to && v.obs_to > from) {
                continue;
            }
            if added.iter().any(|a| a.obs_from < to && a.obs_to > from) {
                continue;
            }
            let next = self.word_chars(right_v.word);
            let mut written_span = self.word_chars(left.word);
            written_span.extend(next.iter());
            let Some(written) = self.fit_span(&written_span, from, to) else { continue };
            let mut best: Option<(Vec<char>, f64, Vec<(i64, i64)>)> = None;
            for form in &alts {
                let mut seq = form.clone();
                seq.extend(next.iter());
                if let Some(fit) = self.fit_span(&seq, from, to) {
                    if best.as_ref().is_none_or(|b| fit.cost < b.1) {
                        best = Some((form.clone(), fit.cost, fit.matches));
                    }
                }
            }
            // The same margin as an added ending: the shorter pair beats the written pair by a consonant.
            let Some(best) = best else { continue };
            if written.cost - best.1 < UNIT {
                continue;
            }
            if !self.suffix_unspoken(best.0.len() as i64, &best.2) {
                continue;
            }
            let mut c = Issue::new(MemorizationErrorClass::WrongWord, left.word, left.word, from, if right_v.obs_from > from { right_v.obs_from } else { left.obs_to });
            c.observed = Some(best.0.iter().collect());
            c.support_range = Some((from, to));
            let mut pair: Vec<char> = best.0.clone();
            pair.extend(next.iter());
            c.pair = Some(pair.into_iter().collect());
            candidates.push(c);
        }
        // No visit of the next word: its phones were matched as the ending. The span is this visit plus whatever was
        // heard before the following settled word, so the onset consonant is inside the fit and cannot also be the suffix.
        for si in 0..settled.len() {
            let left = &visits[settled[si]];
            if left.covered != self.length(left.word) {
                continue;
            }
            if issues.contains_key(&left.word) || candidates.iter().any(|c| c.word == left.word) {
                continue;
            }
            if settled.iter().any(|&k| k != settled[si] && visits[k].word == left.word && self.lexical.matches(visits[k].word as usize, &self.heard_visit(&visits[k]))) {
                continue;
            }
            let partner = self.next_word(left.word);
            if partner >= self.nw() || settled.iter().any(|&k| visits[k].word == partner) {
                continue;
            }
            let alts = self.lexical.dropped_suffixes(left.word as usize);
            if alts.is_empty() {
                continue;
            }
            let later = settled.iter().map(|&k| &visits[k]).find(|v| v.obs_from >= left.obs_to && v.word > left.word);
            let from = left.obs_from;
            let to = match later {
                Some(l) => l.obs_from,
                None => left.obs_to,
            };
            let (hs, he) = js_slice(self.obs.len(), from, to);
            if to <= from || self.obs[hs..he].iter().any(|p| p.junk) {
                continue;
            }
            if visits.iter().enumerate().any(|(k, v)| k != settled[si] && v.word != partner && v.obs_from < to && v.obs_to > from && self.counts(v)) {
                continue;
            }
            if added.iter().any(|a| a.obs_from < to && a.obs_to > from) {
                continue;
            }
            let next = self.word_chars(partner);
            if next.is_empty() {
                continue;
            }
            let mut written_span = self.word_chars(left.word);
            written_span.extend(next.iter());
            let Some(written) = self.fit_span(&written_span, from, to) else { continue };
            let mut best: Option<(Vec<char>, f64, Vec<(i64, i64)>)> = None;
            for form in &alts {
                let mut seq = form.clone();
                seq.extend(next.iter());
                if let Some(fit) = self.fit_span(&seq, from, to) {
                    if best.as_ref().is_none_or(|b| fit.cost < b.1) {
                        best = Some((form.clone(), fit.cost, fit.matches));
                    }
                }
            }
            let Some(best) = best else { continue };
            if written.cost - best.1 < UNIT {
                continue;
            }
            let mut seq: Vec<char> = best.0.clone();
            seq.extend(next.iter());
            let (mut need, mut got) = (0, 0);
            for k in 0..next.len() {
                if is_cons(next[k]) {
                    need += 1;
                    let at = best.0.len() + k;
                    if best.2.iter().any(|m| m.0 == at as i64 && self.obs[m.1 as usize].p == seq[at]) {
                        got += 1;
                    }
                }
            }
            if need == 0 || got < need {
                continue;
            }
            if !self.suffix_unspoken(best.0.len() as i64, &best.2) {
                continue;
            }
            let mut onset_obs = to;
            for m in &best.2 {
                if m.0 >= best.0.len() as i64 {
                    onset_obs = onset_obs.min(m.1);
                }
            }
            let mut c = Issue::new(MemorizationErrorClass::WrongWord, left.word, left.word, from, if onset_obs > from { onset_obs } else { left.obs_to });
            c.observed = Some(best.0.iter().collect());
            c.support_range = Some((from, to));
            c.pair = Some(seq.into_iter().collect());
            c.pair_onset = true;
            candidates.push(c);
        }
        // An added word at an ayah start sits in the greedy phones before word 1, after both seam words already
        // have a complete in-order visit. Pauses and waqf tails are not part of that word. Neighbours, their
        // prefixes and non-Quran phrases are not an addition.
        let visit_words: IndexSet<i64> = visits.iter().map(|v| v.word).collect();
        for &w1 in &visit_words {
            if w1 < first || self.w_empty(w1) || self.ayah_first[self.ayah_of(w1) as usize] != w1 {
                continue;
            }
            let prev = self.prev_word(w1);
            if prev < 0 || self.ayah_of(prev) == self.ayah_of(w1) {
                continue;
            }
            let lefts: Vec<&Visit> = visits.iter().filter(|v| v.word == prev && self.complete(v)).collect();
            let rights: Vec<&Visit> = visits.iter().filter(|v| v.word == w1 && self.complete(v)).collect();
            let mut best: Option<(&Visit, &Visit)> = None;
            for r in &rights {
                for l in &lefts {
                    if l.obs_to > r.obs_from {
                        continue;
                    }
                    if let (Some(lst), Some(rsf)) = (l.step_to, r.step_from) {
                        if rsf < lst {
                            continue;
                        }
                    }
                    let better = match best {
                        None => true,
                        Some((bl, br)) => r.obs_from < br.obs_from || (r.obs_from == br.obs_from && l.obs_to > bl.obs_to),
                    };
                    if better {
                        best = Some((l, r));
                    }
                }
            }
            let Some((bl, br)) = best else { continue };
            if br.obs_from <= bl.obs_to {
                continue;
            }
            let (hs, he) = js_slice(self.obs.len(), bl.obs_to, br.obs_from);
            let raw: Vec<char> = self.obs[hs..he].iter().filter(|p| !p.junk).map(|p| p.p).collect();
            let said = strip_edge(&raw);
            if said.is_empty() || self.phrase_span(&said) {
                continue;
            }
            let said_s: String = said.iter().collect();
            if self.lexical.surplus_word(w1 as usize, &said_s).is_none() {
                continue;
            }
            if let Some(e) = issues.get(&w1) {
                if e.cls != MemorizationErrorClass::AddedWord {
                    continue;
                }
            }
            let mut i = Issue::new(MemorizationErrorClass::AddedWord, w1, w1, bl.obs_to, br.obs_from);
            i.observed = Some(said_s);
            i.lexicon = true;
            issues.insert(w1, i);
        }
        // A mushaf waqf sign inside an ayah, where the reciter actually stops. The previous word is read in its
        // pausal form and the pause is measured from the end of that token's own run, so one held frame of the
        // same class does not eat the silence. Ayah seams stay on the loop above.
        for &right_word in &visit_words {
            if right_word < first || self.w_empty(right_word) || self.ayah_first[self.ayah_of(right_word) as usize] == right_word {
                continue;
            }
            let prev = self.prev_word(right_word);
            if prev < 0 || self.ayah_of(prev) != self.ayah_of(right_word) || !waqf_marked(prev) {
                continue;
            }
            let lefts: Vec<&Visit> = visits.iter().filter(|v| v.word == prev && (self.complete(v) || self.pausal_visit(v))).collect();
            let rights: Vec<&Visit> = visits.iter().filter(|v| v.word == right_word && (self.complete(v) || self.proclitic_cut(v).is_some())).collect();
            let mut best: Option<(&Visit, &Visit)> = None;
            for r in &rights {
                for l in &lefts {
                    if l.obs_to > r.obs_from {
                        continue;
                    }
                    if let (Some(lst), Some(rsf)) = (l.step_to, r.step_from) {
                        if rsf < lst {
                            continue;
                        }
                    }
                    let better = match best {
                        None => true,
                        Some((bl, br)) => r.obs_from < br.obs_from || (r.obs_from == br.obs_from && l.obs_to > bl.obs_to),
                    };
                    if better {
                        best = Some((l, r));
                    }
                }
            }
            let Some((bl, br)) = best else { continue };
            // A waqf-tail phone can sit just outside the pausal visit. The silence is after that phone.
            let cut = if self.complete(br) { br.obs_from } else { self.proclitic_cut(br).unwrap() };
            let mut pause_at = bl.obs_to - 1;
            while pause_at + 1 < cut && WAQF_EDGE.contains(&self.obs[(pause_at + 1) as usize].p) {
                pause_at += 1;
            }
            if cut <= bl.obs_to || !self.run_end_pause(pause_at) {
                continue;
            }
            let (hs, he) = js_slice(self.obs.len(), bl.obs_to, cut);
            let raw: Vec<char> = self.obs[hs..he].iter().filter(|p| !p.junk).map(|p| p.p).collect();
            let said = strip_edge(&raw);
            if said.is_empty() || self.phrase_span(&said) {
                continue;
            }
            let said_s: String = said.iter().collect();
            if self.lexical.surplus_word(right_word as usize, &said_s).is_none() {
                continue;
            }
            if let Some(e) = issues.get(&right_word) {
                if e.cls != MemorizationErrorClass::AddedWord {
                    continue;
                }
            }
            let mut i = Issue::new(MemorizationErrorClass::AddedWord, right_word, right_word, bl.obs_to, cut);
            i.observed = Some(said_s);
            i.lexicon = true;
            issues.insert(right_word, i);
        }
        // A spelled span can be lent to either neighbour by the greedy alignment.
        // Use visits only to bound the seam, then certify presence on the posteriors
        // left after excision. No complete visit or initial ownership is required.
        // Without certificates or a discovery callback, this path cannot emit.
        let inspect_seams = self.options_seam_insertion.is_some() || !self.insertion_evidence.is_empty();
        let mut seam_pauses: Vec<i64> = vec![0];
        let mut seam_junk: Vec<i64> = vec![0];
        let mut seam_utterances: Vec<(i64, i64)> = Vec::new();
        let mut utterance_from: i64 = -1;
        let obs0_start = self.obs[0].start;
        self.seam_excision_cache.retain(|_, v| !(v.until < obs0_start));
        let frames_ok = self.frames.as_ref().is_some_and(|f| f.start_frame() >= 0);
        if inspect_seams && frames_ok {
            for i in 0..self.obs.len() {
                let p = seam_pauses[i] + self.run_end_pause(i as i64) as i64;
                seam_pauses.push(p);
                let j = seam_junk[i] + self.obs[i].junk as i64;
                seam_junk.push(j);
                if seam_pauses[i + 1] > seam_pauses[i] {
                    if utterance_from >= 0 {
                        seam_utterances.push((utterance_from, i as i64 + 1));
                    }
                    utterance_from = i as i64 + 1;
                }
            }
        }
        seam_utterances.sort_by(|a, b| ((b.1 - b.0).cmp(&(a.1 - a.0))).then(a.0.cmp(&b.0)));
        if inspect_seams && frames_ok {
            for &w1 in &visit_words {
                if w1 < first || self.length(w1) == 0 || self.decided.contains(&w1) || issues.get(&w1).is_some_and(|i| i.lexicon) {
                    continue;
                }
                let prev = self.prev_word(w1);
                let w2 = self.next_word(w1);
                if prev < 0 || w2 >= self.nw() || self.index.words[prev as usize].surah != self.index.words[w1 as usize].surah {
                    continue;
                }
                let inner_seam = self.ayah_of(prev) == self.ayah_of(w1);
                if if inner_seam { !waqf_marked(prev) } else { self.ayah_first[self.ayah_of(w1) as usize] != w1 } {
                    continue;
                }
                let lefts: Vec<&Visit> = visits.iter().filter(|v| v.word == prev && v.obs_from >= 0 && v.obs_to > v.obs_from).collect();
                let ends: Vec<&Visit> = visits.iter().filter(|v| v.word == w2 && v.obs_from >= 0 && v.obs_to > v.obs_from).collect();
                let mut found: Option<Issue> = None;
                for left in &lefts {
                    for end in &ends {
                        if found.is_some() || left.obs_to > end.obs_from {
                            continue;
                        }
                        let (from, to) = (left.obs_from, end.obs_to);
                        let f0 = self.obs[from as usize].start;
                        let f1 = self.obs[to as usize - 1].end + 1;
                        let (fs, fe) = {
                            let f = self.frames.as_ref().unwrap();
                            (f.start_frame(), f.end_frame())
                        };
                        if f0 < fs || f1 > fe {
                            continue;
                        }
                        if inner_seam && seam_pauses[end.obs_from as usize] == seam_pauses[from as usize] {
                            continue;
                        }
                        if !seam_utterances.iter().any(|s| s.0 >= from && s.1 <= end.obs_from) {
                            continue;
                        }
                        let key = serde_json::to_string(&serde_json::json!([
                            w1,
                            f0,
                            f1,
                            self.obs[from as usize..end.obs_from as usize].iter().map(|p| serde_json::json!([p.p.to_string(), p.start, p.end, p.junk])).collect::<Vec<_>>()
                        ]))
                        .unwrap();
                        if let Some(cached) = self.seam_excision_cache.get(&key) {
                            if let Some((cf, ct, said)) = &cached.span {
                                let mut i = Issue::new(MemorizationErrorClass::AddedWord, w1, w1, from + cf, from + ct);
                                i.observed = Some(said.clone());
                                i.lexicon = true;
                                found = Some(i);
                            }
                            continue;
                        }
                        let forms: Vec<Vec<Vec<char>>> = [prev, w1, w2]
                            .iter()
                            .map(|&wi| {
                                let mut set: IndexSet<Vec<char>> = IndexSet::new();
                                for f in [self.word_chars(wi), self.iso_form(wi)] {
                                    if !f.is_empty() {
                                        set.insert(f);
                                    }
                                }
                                set.into_iter().collect()
                            })
                            .collect();
                        // Longer spans first: a whole word takes precedence over its lexical tail.
                        for &(a, b) in &seam_utterances {
                            if found.is_some() {
                                break;
                            }
                            if a < from || b > end.obs_from {
                                continue;
                            }
                            if seam_junk[b as usize] != seam_junk[a as usize] {
                                continue;
                            }
                            // Excision must take an entire pause-bounded utterance, not a fragment
                            // of a word or a held run that the remaining frames can still explain.
                            let raw = self.heard_str(a, b);
                            let said: Vec<char> = strip_edge(&surplus_nasal(&raw).chars().collect::<Vec<_>>());
                            let said_s: String = said.iter().collect();
                            if said.is_empty() || self.lexical.surplus_word(w1 as usize, &said_s).is_none() || self.phrase_span(&said) {
                                continue;
                            }
                            if self.lexical.fragment_of_seam(w1 as usize, &said_s) {
                                continue;
                            }
                            let id_of = |p: char| self.token_id.get(&p).copied().unwrap_or(0);
                            let margins = excised_neighbour_margins(self.frames.as_ref().unwrap(), &id_of, &forms, f0, f1, (self.obs[a as usize].start, self.obs[b as usize - 1].end + 1));
                            let Some(margins) = margins else { continue };
                            if margins.iter().any(|&m| m < PHRASE_SWITCH) {
                                continue;
                            }
                            let preceding = self.prev_word(prev);
                            let mut prefixes: Vec<&Visit> = visits.iter().filter(|v| v.word == preceding && self.ayah_of(preceding) == self.ayah_of(prev) && v.obs_from >= 0 && v.obs_to <= left.obs_from).collect();
                            prefixes.sort_by(|x, y| y.obs_to.cmp(&x.obs_to));
                            let candidate = SeamInsertionCandidate {
                                word: w1,
                                said: said_s.clone(),
                                from_frame: self.obs[a as usize].start,
                                to_frame: self.obs[b as usize - 1].end + 1,
                                seam_from_frame: f0,
                                seam_to_frame: f1,
                                prefix_frame: prefixes.first().map(|p| self.obs[p.obs_from as usize].start),
                            };
                            let permitted = match &self.options_seam_insertion {
                                Some(f) => f(&candidate),
                                None => self.insertion_evidence.get(&self.insertion_key_for(w1, &said_s, candidate.from_frame, candidate.to_frame)).copied().unwrap_or(0.0) > 0.5,
                            };
                            if !permitted {
                                continue;
                            }
                            let mut i = Issue::new(MemorizationErrorClass::AddedWord, w1, w1, a, b);
                            i.observed = Some(said_s);
                            i.lexicon = true;
                            found = Some(i);
                            break;
                        }
                        let span = found.as_ref().map(|f| (f.obs_from - from, f.obs_to - from, f.observed.clone().unwrap()));
                        self.seam_excision_cache.insert(key, SeamCacheEntry { until: f1, span });
                    }
                }
                if let Some(f) = found {
                    issues.insert(w1, f);
                }
            }
        }
        step_edits.sort_by(|a, b| b.lo.cmp(&a.lo));
        for e in step_edits {
            steps.splice(e.lo..e.hi, e.path);
        }
        // The identical two-word lead plus a locked ayah end closes this choice. Score only the greedy
        // phones before its labelled pause, treating waqf tails and held sounds identically on both sides.
        // These candidates still need affirmative posterior support and the unchanged weak-evidence gate.
        if self.rank_omission && self.tracker_locked {
            for slot in &visits {
                let wi = slot.word;
                let Some(fillers) = self.formulas.get(&(wi as usize)) else { continue };
                if slot.obs_from < 0 || slot.obs_to <= slot.obs_from || slot.step_from.is_none() {
                    continue;
                }
                if wi < first || self.decided.contains(&wi) {
                    continue;
                }
                if self.cursor != wi && self.locked_ayah.get(&self.ayah_of(wi)).map_or(-1, |s| s.word_to) < wi {
                    continue;
                }
                let left = visits.iter().find(|v| v.word == wi - 1 && v.obs_to <= slot.obs_from && self.counts(v) && !self.wrong(v, None));
                let lead = left.and_then(|l| visits.iter().find(|v| v.word == wi - 2 && v.obs_to <= l.obs_from && self.counts(v) && !self.wrong(v, None)));
                if left.is_none() || lead.is_none() {
                    continue;
                }
                let from = slot.obs_from;
                let next = visits.iter().find(|v| v.obs_from >= slot.obs_to && v.word > wi);
                let limit = next.map_or(self.obs.len() as i64, |n| n.obs_from);
                let mut to = slot.obs_to;
                while to < limit && !self.labelled_pause(to - 1) {
                    to += 1;
                }
                if !self.labelled_pause(to - 1) {
                    continue;
                }
                let (hs, he) = js_slice(self.obs.len(), from, to);
                if self.obs[hs..he].iter().any(|p| p.junk) {
                    continue;
                }
                let sf = (slot.step_from.unwrap() as usize).min(steps.len());
                let path: Vec<&Step> = steps[sf..].iter().filter(|s| s.obs().is_some_and(|o| o >= from && o < to)).collect();
                if path.len() as i64 != to - from
                    || path.iter().any(|s| match s {
                        Step::Diag { ref_, .. } => self.word_at(*ref_) != wi,
                        Step::Ins { at, .. } => self.word_at(*at) != wi,
                        _ => true,
                    })
                {
                    continue;
                }
                let said = strip_edge(&self.heard_chars(from, to));
                let phones = |s: &[char]| collapse_held(&strip_edge(s));
                if said.is_empty() {
                    continue;
                }
                let written = self.word_chars(wi);
                let mut best = span_log_p(&phones(&said), &phones(&written), &self.omission_channel);
                let mut alternative: Option<&Vec<char>> = None;
                for filler in fillers {
                    let score = span_log_p(&phones(&said), &phones(filler), &self.omission_channel);
                    if score > best {
                        best = score;
                        alternative = Some(filler);
                    }
                }
                if alternative.is_none() {
                    continue;
                }
                let mut c = Issue::new(MemorizationErrorClass::WrongWord, wi, wi, from, to);
                c.observed = Some(said.iter().collect());
                candidates.push(c);
            }
        }
        // A twin that only drops the madd before a hamza. Waqf still removes that vowel, so a labelled pause stays
        // quiet. Everywhere else the span has to be shorter than this reciter's own matched madd munfasil.
        let (flags, _) = self.madd_now(&steps);
        for m in flags {
            if issues.contains_key(&m.word) || self.decided.contains(&m.word) {
                continue;
            }
            let drop = &self.madd.drops[&(m.word as usize)];
            let visit = visits.iter().find(|v| v.word == m.word && v.obs_from >= 0 && v.obs_from <= m.cons_obs && v.obs_to > m.cons_obs);
            let mut i = Issue::new(MemorizationErrorClass::WrongWord, m.word, m.word, visit.map_or(m.cons_obs, |v| v.obs_from), m.hamza_obs);
            i.observed = Some(drop.alt.iter().collect());
            i.madd = true;
            issues.insert(m.word, i);
            right.shift_remove(&m.word);
        }
        let keys: Vec<i64> = issues.keys().copied().collect();
        for wi in keys {
            let issue = issues[&wi].clone();
            if issue.phrase.is_some() || issue.word != wi {
                continue;
            }
            if issue.cls != MemorizationErrorClass::WrongWord && issue.cls != MemorizationErrorClass::OmittedWord {
                continue;
            }
            let Some(slot) = self.closing_slot(&visits, wi, issue.obs_from) else { continue };
            let phones = self.slot_text(slot.0, slot.1);
            if !self.manner_contradicts(wi, &phones) {
                continue;
            }
            if issue.cls == MemorizationErrorClass::WrongWord && issue.last == wi {
                issues.get_mut(&wi).unwrap().manner = true;
                continue;
            }
            // An omission already raised on this word. Speech in the slot (two non-blank tokens, one a
            // consonant) that contradicts the pausal final becomes that same accusation as a wrong word.
            if issue.cls != MemorizationErrorClass::OmittedWord || issue.word != wi {
                continue;
            }
            let consonant = phones.iter().any(|&p| is_cons(p) || manner_of(p) == Some(Manner::Nasal));
            if phones.len() < 2 || !consonant {
                continue;
            }
            let mut i = Issue::new(MemorizationErrorClass::WrongWord, wi, wi, slot.0, slot.1);
            i.observed = Some(phones.iter().collect());
            i.string_path = true;
            i.manner = true;
            issues.insert(wi, i);
        }
        let bound: IndexSet<i64> = last.keys().copied().collect();
        let counted: Vec<Visit> = visits.iter().filter(|v| self.counts(v)).cloned().collect();
        Some(Judged { issues, lexical: candidates, head, furthest: reached, steps, right, bound, visits: counted })
    }

}
