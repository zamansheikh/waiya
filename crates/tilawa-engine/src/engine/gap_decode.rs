//! Upstream `src/engine/gap-decode.ts`: context-free decode of the gaps between matched words.
//!
//! Context-free gap decode. The streaming model carries a long left context, so speech in a pause between two
//! matched words can come out blank or as the verse word the pause should not contain. A second decode of just
//! that gap has no verse context. Phonemes it recovers, and that are not the anchored neighbours, are the ones
//! the checker's added-word rule can confirm.
//!
//! `GAP_PAD_S` is both the audio kept either side of the gap (so the cropped model still sees the consonants at
//! the edges) and the shortest gap worth re-decoding: anything shorter is neighbour audio, not a pause.
//! `GAP_MIN_CONF` is the checker's default confidence for treating a decoded phone as sure.

use super::align::{align, AlignmentOp};
use super::evidence::DecodedPhoneme;
use super::fuzzy::is_consonant;
use crate::js;

pub const GAP_PAD_S: f64 = 0.3;
pub const GAP_MIN_CONF: f64 = 0.6;

/// The checker's `MIN_ADDED`: fewer phones than this never become an added word.
const MIN_ADDED: usize = 3;

/// Upstream's `GapPhoneme` (`p`, `start`, `end`, `conf`) is a structural subset of `DecodedPhoneme`; the same struct
/// is used so a spliced phoneme keeps its other fields (`{ ...p, start, end }`).
pub type GapPhoneme = DecodedPhoneme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordGap {
    /// Half-open frame range between the left word's last aligned phone and the right word's first.
    pub from_frame: i64,
    pub to_frame: i64,
    /// Reference phonemes of the anchored words.
    pub left: String,
    pub right: String,
}

pub fn min_gap_frames(frame_ms: f64) -> i64 {
    js::max(1.0, js::math_round((GAP_PAD_S * 1000.0) / frame_ms)) as i64
}

/// Phones already in the gap are replaced by the cropped decode; everything outside the gap stays.
pub fn place_gap(phonemes: &[GapPhoneme], gap: &WordGap, kept: &[GapPhoneme]) -> Vec<GapPhoneme> {
    let placed = kept.iter().map(|p| {
        let mut q = p.clone();
        q.start = gap.from_frame.max((gap.to_frame - 1).min(p.start));
        q.end = gap.from_frame.max((gap.to_frame - 1).min(p.start.max(p.end)));
        q
    });
    let mut out: Vec<GapPhoneme> = phonemes
        .iter()
        .filter(|p| {
            let centre = (p.start + p.end) as f64 / 2.0;
            centre < gap.from_frame as f64 || centre >= gap.to_frame as f64
        })
        .cloned()
        .chain(placed)
        .collect();
    // `a.start - b.start || a.end - b.end`, stable.
    out.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)));
    out
}

/// An insertion the checker can call an added word: at least `MIN_ADDED` phones and two consonants.
/// Shorter recoveries are breath, a held waqf vowel, or one noisy edge, and are not spliced.
pub fn gap_carries_addition(phones: &[GapPhoneme]) -> bool {
    if phones.len() < MIN_ADDED {
        return false;
    }
    let mut consonants = 0;
    for ph in phones {
        let mut it = ph.p.chars();
        if let (Some(c), None) = (it.next(), it.next()) {
            if is_consonant(c) {
                consonants += 1;
            }
        }
    }
    consonants >= 2
}

/// Phones from a context-free decode of the padded gap whose centres lie in `[gap_start, gap_end)`,
/// dropping a prefix that repeats the left word and a suffix that repeats the right word.
pub fn recover_gap_phonemes(decoded: &[GapPhoneme], gap_start: i64, gap_end: i64, left: &str, right: &str) -> Vec<GapPhoneme> {
    let mid: Vec<&GapPhoneme> = decoded
        .iter()
        .filter(|p| {
            let centre = (p.start + p.end) as f64 / 2.0;
            centre >= gap_start as f64 && centre < gap_end as f64
        })
        .collect();
    let joined = |from: usize, to: usize| -> String { mid[from..to].iter().map(|p| p.p.as_str()).collect() };
    let mut a = 0usize;
    let left_chars: Vec<char> = left.chars().collect();
    let mut k = mid.len().min(left_chars.len());
    while k > 0 {
        if left.ends_with(&joined(0, k)) {
            a = k;
            break;
        }
        k -= 1;
    }
    let last = left_chars.last().map(|c| c.to_string());
    while a < mid.len() && last.is_some() && Some(&mid[a].p) == last.as_ref() {
        a += 1;
    }
    let mut b = mid.len();
    let right_chars: Vec<char> = right.chars().collect();
    let mut k = (b - a).min(right_chars.len());
    while k > 0 {
        if right.starts_with(&joined(b - k, b)) {
            b -= k;
            break;
        }
        k -= 1;
    }
    let first = right_chars.first().map(|c| c.to_string());
    while b > a && first.is_some() && Some(&mid[b - 1].p) == first.as_ref() {
        b -= 1;
    }
    mid[a..b].iter().map(|&p| p.clone()).collect()
}

/// Arguments of upstream's `interWordGaps({ ... })`.
pub struct InterWordGapsArgs<'a> {
    pub phonemes: &'a [char],
    pub from: usize,
    pub to: usize,
    pub word_at: &'a dyn Fn(usize) -> usize,
    pub word_text: &'a dyn Fn(usize) -> String,
    pub obs: &'a [GapPhoneme],
    pub min_frames: i64,
    pub min_conf: Option<f64>,
}

struct Seg {
    wi: usize,
    first: i64,
    last: i64,
    confident: bool,
}

/// Frame gaps between consecutive reference words in one monotonic recitation of `obs` against `phonemes[from, to)`.
/// A word anchors a side only when some phone aligned to it is at least `minConf`. The boundary itself is that
/// word's first and last aligned phone, so a low-confidence tail of the word stays with the word.
pub fn inter_word_gaps(args: &InterWordGapsArgs) -> Vec<WordGap> {
    let min_conf = args.min_conf.unwrap_or(GAP_MIN_CONF);
    let (from, to, obs) = (args.from, args.to, args.obs);
    if obs.is_empty() || to <= from {
        return Vec::new();
    }
    let reference = &args.phonemes[from.min(args.phonemes.len())..to.min(args.phonemes.len()).max(from.min(args.phonemes.len()))];
    let heard: Vec<char> = obs.iter().flat_map(|p| p.p.chars()).collect();
    let path = align(reference, &heard);
    let mut segs: Vec<Seg> = Vec::new();
    for op in &path {
        let (ref_at, obs_at) = match op {
            AlignmentOp::Match { ref_at, obs_at, .. } | AlignmentOp::Sub { ref_at, obs_at, .. } => (*ref_at, *obs_at),
            _ => continue,
        };
        let wi = (args.word_at)(from + ref_at);
        let ph = &obs[obs_at];
        match segs.last_mut() {
            Some(tail) if tail.wi == wi => {
                tail.last = ph.end;
                if ph.conf >= min_conf {
                    tail.confident = true;
                }
            }
            _ => segs.push(Seg { wi, first: ph.start, last: ph.end, confident: ph.conf >= min_conf }),
        }
    }
    let mut gaps: Vec<WordGap> = Vec::new();
    for i in 0..segs.len().saturating_sub(1) {
        let left = &segs[i];
        let right = &segs[i + 1];
        if right.wi != left.wi + 1 || !left.confident || !right.confident {
            continue;
        }
        let from_frame = left.last + 1;
        let to_frame = right.first;
        if to_frame - from_frame < args.min_frames {
            continue;
        }
        let left_text = (args.word_text)(left.wi);
        let right_text = (args.word_text)(right.wi);
        if left_text.is_empty() || right_text.is_empty() {
            continue;
        }
        gaps.push(WordGap { from_frame, to_frame, left: left_text, right: right_text });
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ph(p: &str, start: i64, end: i64) -> GapPhoneme {
        DecodedPhoneme { p: p.into(), start, end, conf: 0.9, seam_insertions: None }
    }

    #[test]
    fn min_gap_frames_rounds_and_floors_at_one() {
        assert_eq!(min_gap_frames(40.0), 8);
        assert_eq!(min_gap_frames(1000.0), 1);
    }

    #[test]
    fn placing_a_gap_replaces_what_was_in_it() {
        let gap = WordGap { from_frame: 10, to_frame: 20, left: "a".into(), right: "b".into() };
        let all = vec![ph("ب", 0, 2), ph("ت", 12, 13), ph("ث", 30, 31)];
        let out = place_gap(&all, &gap, &[ph("ج", 5, 40)]);
        let ps: Vec<&str> = out.iter().map(|p| p.p.as_str()).collect();
        assert_eq!(ps, ["ب", "ج", "ث"]);
        assert_eq!((out[1].start, out[1].end), (10, 19));
    }

    #[test]
    fn recovery_drops_the_neighbours_echo() {
        let decoded = vec![ph("ب", 10, 10), ph("ت", 11, 11), ph("ث", 12, 12), ph("ج", 13, 13), ph("ح", 14, 14)];
        // `left` ends with the decoded "ب" and `right` starts with the decoded "ح".
        let kept = recover_gap_phonemes(&decoded, 10, 15, "نب", "حز");
        assert_eq!(kept.iter().map(|p| p.p.as_str()).collect::<String>(), "تثج");
        assert!(gap_carries_addition(&kept));
    }
}
