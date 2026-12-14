//! Not upstream's: the words said before the tracker found the place.
//!
//! When a reciter goes to another place in the middle of a session, the tracker notices only once the speech has stopped
//! fitting the old place, and keeps few of the phonemes from before that. The new run (`observed[0].span`) then starts a
//! word or more after the one the reciter started on, and a screen that lights the run leaves those words dark. The same
//! happens when the first lock comes from the latest phonemes only.
//!
//! [`LookBack`] keeps the last phonemes heard and, when a run starts, fits them backwards from the run's first word to
//! the words before it, word by word, until one doesn't fit. A word counts only on its own evidence: nothing is assumed
//! from where an ayah starts. The engine's events are not changed, so parity with upstream is untouched.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::engine::events::{PositionEvent, TrackerState, WordRef};
use crate::engine::evidence::PhonemeEvidence;
use crate::engine::gap_decode::min_gap_frames;
use crate::engine::reference::ReferenceIndex;

/// Phonemes kept: about 20 seconds of a fast recitation.
const KEPT: usize = 256;
/// A word before the run was said when its phonemes cost at most this many edits each.
const MAX_WORD_COST: f64 = 0.35;
/// A word with fewer phonemes than this ("ma", "fi", "la") is found by chance in other speech: it counts only next to a
/// longer word that was said before it, or right after a pause.
const MIN_OWN: usize = 5;

#[derive(Debug, Clone, Copy)]
struct Heard {
    p: char,
    start: i64,
    end: i64,
}

/// The run being followed: where the tracker says it starts, and where it was heard to start.
#[derive(Debug, Clone, Copy)]
struct Run {
    tracked: WordRef,
    heard: WordRef,
}

pub struct LookBack {
    index: Arc<ReferenceIndex>,
    heard: VecDeque<Heard>,
    frame_ms: f64,
    run: Option<Run>,
}

impl LookBack {
    pub fn new(index: Arc<ReferenceIndex>) -> Self {
        Self { index, heard: VecDeque::new(), frame_ms: 0.0, run: None }
    }

    /// Phonemes heard, in order.
    pub fn hear(&mut self, e: &PhonemeEvidence) {
        self.frame_ms = e.frame_ms;
        for ph in &e.phonemes {
            let mut it = ph.p.chars();
            let (Some(p), None) = (it.next(), it.next()) else { continue };
            if Some(p) == self.index.boundary {
                continue;
            }
            if self.heard.len() == KEPT {
                self.heard.pop_front();
            }
            self.heard.push_back(Heard { p, start: ph.start, end: ph.end });
        }
    }

    /// The first word said in the run `event` is in: the run's own start, or a word before it. `None` without a place.
    /// Only a locked place is looked back from; a guess (`acquiring`, `ambiguous`) starts where the tracker says.
    pub fn run_start(&mut self, event: &PositionEvent) -> Option<WordRef> {
        if event.state != TrackerState::Locked {
            self.run = None;
            return event.observed.first().map(|c| c.span.start);
        }
        let best = event.observed.first()?;
        let tracked = best.span.start;
        if let Some(run) = self.run {
            if run.tracked == tracked {
                return Some(run.heard);
            }
        }
        let heard = match (self.find(&tracked), self.find(&best.word)) {
            (Some(from), Some(to)) if from <= to => self.index.words[self.back_from(from, to, event.time_ms)].word_ref(),
            _ => tracked,
        };
        self.run = Some(Run { tracked, heard });
        Some(heard)
    }

    fn find(&self, w: &WordRef) -> Option<usize> {
        self.index.words.binary_search_by(|x| (x.surah, x.ayah, x.word).cmp(&(w.surah, w.ayah, w.word))).ok()
    }

    /// The earliest word before `from` that the speech up to `time_ms` also says, when it ends in the word `to`.
    fn back_from(&self, from: usize, to: usize, time_ms: f64) -> usize {
        let words = &self.index.words;
        let heard: Vec<Heard> = self.heard.iter().copied().filter(|h| h.start as f64 * self.frame_ms < time_ms).collect();
        let n = heard.len();
        // As many words before it as the kept speech could hold, in the same surah.
        let mut first = from;
        while first > 0 && words[first - 1].surah == words[from].surah && words[to].end - words[first - 1].start <= n + MIN_OWN {
            first -= 1;
        }
        if first == from || n == 0 {
            return from;
        }
        // Both read backwards: `cost[j]`, the edits that fit the text from a word's start to the end of `to` to the last
        // `j` phonemes heard. The end of `to` may not have been said yet.
        let unsaid = words[to].end - words[to].start;
        let mut cost: Vec<usize> = (0..=n).collect();
        let mut best: Vec<(usize, usize)> = vec![(usize::MAX, 0); from - first + 1];
        for wi in (first..=to).rev() {
            for (k, at) in (words[wi].start..words[wi].end).rev().enumerate() {
                let p = self.index.phonemes[at];
                let mut diagonal = cost[0];
                cost[0] = if wi == to && k < unsaid { 0 } else { cost[0] + 1 };
                for j in 1..=n {
                    let step = (diagonal + usize::from(heard[n - j].p != p)).min(cost[j] + 1).min(cost[j - 1] + 1);
                    diagonal = cost[j];
                    cost[j] = step;
                }
            }
            if wi <= from {
                // The fewest phonemes among equals: the word starts at the latest place that explains it.
                best[wi - first] = cost.iter().enumerate().map(|(j, &c)| (c, j)).min().expect("never empty");
            }
        }
        let gap = min_gap_frames(self.frame_ms);
        let mut said = from;
        for wi in (first..from).rev() {
            let length = words[wi].end - words[wi].start;
            if length == 0 {
                continue; // Written but not heard on its own (assimilated): it goes with the word before it.
            }
            let next = best[wi + 1 - first].0;
            let (c, j) = best[wi - first];
            if c.saturating_sub(next) as f64 > MAX_WORD_COST * length as f64 {
                break;
            }
            // Where the word's speech starts, and whether the reciter had just been silent.
            let onset = j == n || (j > 0 && heard[n - j].start - heard[n - j - 1].end > gap);
            if length >= MIN_OWN || onset {
                said = wi;
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::events::{PositionCandidate, WordSpan, EVENT_SCHEMA_VERSION};
    use crate::engine::evidence::DecodedPhoneme;
    use crate::engine::reference::{finish, ReferenceExtra, ReferenceWord};

    /// Two surahs of one ayah each; a word per space.
    fn index() -> Arc<ReferenceIndex> {
        let (mut phonemes, mut words) = (Vec::new(), Vec::new());
        for (s, text) in [(1, "qwert yuiop asdfg"), (2, "zxcvb ma hjkln lo gfdsa poiuy")] {
            for (i, w) in text.split(' ').enumerate() {
                let start = phonemes.len();
                phonemes.extend(w.chars());
                words.push(ReferenceWord { surah: s, ayah: 1, word: i as u32 + 1, start, end: phonemes.len() });
            }
        }
        let extra = ReferenceExtra { boundary: Some('|'), ..Default::default() };
        Arc::new(finish("t", "t", "abcdefghijklmnopqrstuvwxyz|", phonemes, words, extra))
    }

    /// Speech, one phoneme every 100 ms; `_` is a pause of half a second. Returns when it ended, ms.
    fn say(l: &mut LookBack, from_ms: f64, text: &str) -> f64 {
        let mut frame = (from_ms / 20.0) as i64;
        for c in text.chars() {
            match c {
                ' ' => continue,
                '_' => frame += 25,
                p => {
                    let ph = DecodedPhoneme { p: p.to_string(), start: frame, end: frame + 1, conf: 1.0, seam_insertions: None };
                    let e = PhonemeEvidence { inventory: "t".into(), frame_ms: 20.0, phonemes: vec![ph], posteriors: None, heads: None, decoded_to: None };
                    l.hear(&e);
                    frame += 5;
                }
            }
        }
        frame as f64 * 20.0
    }

    fn at(time_ms: f64, state: TrackerState, from: (u32, u32), to: (u32, u32)) -> PositionEvent {
        let w = |(surah, word)| WordRef { surah, ayah: 1, word };
        PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms,
            reference_version: "t".into(),
            expected: None,
            observed: vec![PositionCandidate { word: w(to), span: WordSpan { start: w(from), end: w(to) }, confidence: 1.0, cost: 0.0, per: 0.0, prefix: None }],
            state,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        }
    }

    /// The word a run that the tracker starts at 2:1:`from` is heard from, after `speech`.
    fn heard(speech: &str, from: u32, to: u32) -> u32 {
        let mut l = LookBack::new(index());
        let end = say(&mut l, 0.0, speech);
        let w = l.run_start(&at(end, TrackerState::Locked, (2, from), (2, to))).unwrap();
        assert_eq!((w.surah, w.ayah), (2, 1));
        w.word
    }

    #[test]
    fn words_said_before_the_place_was_found_are_found() {
        assert_eq!(heard("qwert yuiop _ zxcvb ma hjkln lo gfdsa", 5, 5), 1);
        assert_eq!(heard("qwert yuiop _ hjkln lo gfdsa", 5, 5), 3, "from the middle: not back to the ayah's start");
        assert_eq!(heard("qwert yuiop _ hjkxn lo gfdsa", 5, 5), 3, "one sound misheard");
        assert_eq!(heard("hjkln lo gfd", 5, 5), 3, "while the last word is still being said");
    }

    #[test]
    fn words_not_said_stay_out() {
        assert_eq!(heard("qwert yuiop _ gfdsa poiuy", 5, 6), 5);
        assert_eq!(heard("gfdsa poiuy", 5, 6), 5, "nothing was heard before it");
        assert_eq!(heard("zxcvb _ gfdsa", 5, 5), 5, "three words left out: the first is not reached across them");
    }

    #[test]
    fn a_short_word_needs_a_pause_or_a_longer_one_before_it() {
        assert_eq!(heard("qwert yuilo gfdsa", 5, 5), 5, "\"lo\" is the end of another word here");
        assert_eq!(heard("qwert yuiop _ lo gfdsa", 5, 5), 4, "here the reciter started on it");
        assert_eq!(heard("lo gfdsa", 5, 5), 4, "or the session did");
    }

    #[test]
    fn a_run_keeps_the_start_it_was_given() {
        let mut l = LookBack::new(index());
        let end = say(&mut l, 0.0, "qwert _ hjkln lo gfdsa");
        assert_eq!(l.run_start(&at(end, TrackerState::Locked, (2, 5), (2, 5))).unwrap().word, 3);
        let end = say(&mut l, end, &"qwert".repeat(60)); // Long after, when that speech is no longer kept.
        assert_eq!(l.run_start(&at(end, TrackerState::Locked, (2, 5), (2, 6))).unwrap().word, 3);
        assert_eq!(l.run_start(&at(end, TrackerState::Locked, (1, 1), (1, 1))).unwrap().surah, 1, "another run");
    }

    #[test]
    fn a_guess_is_not_looked_back_from() {
        let mut l = LookBack::new(index());
        let end = say(&mut l, 0.0, "hjkln lo gfdsa");
        for state in [TrackerState::Ambiguous, TrackerState::Acquiring] {
            assert_eq!(l.run_start(&at(end, state, (2, 5), (2, 5))).unwrap().word, 5);
        }
        let mut nowhere = at(end, TrackerState::Lost, (2, 5), (2, 5));
        nowhere.observed.clear();
        assert_eq!(l.run_start(&nowhere), None);
        assert_eq!(l.run_start(&at(end, TrackerState::Locked, (2, 5), (2, 5))).unwrap().word, 3);
    }
}
