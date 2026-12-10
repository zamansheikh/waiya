//! Upstream `src/engine/tracker.ts`: follows a reciter word by word through the Quran from decoded phoneme evidence
//! and emits `position` events.
//!
//! `createTracker` returned an object of closures over shared state; here the state is the [`Tracker`] struct and the
//! closures are its methods, in upstream's order. A TS default argument became an `Option` (`None` is the default) or an
//! explicit constant argument; a thrown `EvidenceError` is a `Result`. Phoneme strings are `Vec<char>` (one token is one
//! `char` for the shipped inventories); word and phoneme indices are `usize`, except where upstream uses `-1` as "none"
//! (`i64`). Where upstream compares events by `JSON.stringify` (`bare`, the local event's "unchanged" test) the port
//! compares the same fields.
//!
//! `trace` closures (`(from) => TrackerTrace`) read the tracker's state when they are called, which can be after it
//! changed (a lock's `startLocal` runs before its event's trace is built); [`TraceFn`] defers the same way.

// Upstream's statement shapes are kept, so the port can be diffed against the next release.
#![allow(clippy::collapsible_if, clippy::int_plus_one, clippy::needless_range_loop)]

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;

use super::align::AlignmentOp;
use super::ctc::PosteriorFrames;
use super::events::{
    EngineEvent, Hold, PositionCandidate, PositionEvent, Prefix, Relocated, TraceCandidate, TraceDecision, TrackerState, TrackerTrace,
    TrackerTransition, WordRef, WordSpan, EVENT_SCHEMA_VERSION,
};
use super::evidence::{DecodedPhoneme, EvidenceError, PhonemeEvidence};
use super::fuzzy::{
    align_substring, collapse_held, fit_bounds, growing_fit, insertion_cost, is_consonant, is_held, AlignOptions, GrowingFit, MID_WORD_START, UNIT,
};
use super::gap_decode::min_gap_frames;
use super::hypotheses::{Hypotheses, HypothesisCandidate, HypothesisOptions};
use super::local::{create_local_search_with, LocalIndex, LocalPassage, LocalPosition, LocalSaved, LocalSearch, LocalSearchOptions, LocalStart};
use super::multihead::split_boundaries;
use super::parallel_phrases::letter_skeleton;
use super::reference::{normalize_phonemes_for_reference, AyahRef, PhraseAsset, ReferenceIndex};
use super::slot_spans::{continuation_decision, longest_span_at, slot_spans, span_id, ContinuationCandidate, SlotSpan};
use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerMode {
    Free,
    Memorization,
}

/// `prior?: { surah, ayah, weight }`: bonus for the intended or filename ayah (full) and its neighbours (half).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prior {
    pub surah: f64,
    pub ayah: f64,
    pub weight: f64,
}

/// `priorRange?: { ranges: { from, to }[], weight }`: full prior bonus, uniformly, for any ayah inside one of the
/// inclusive ranges (a surah or a page); `ayah: Infinity` ends at the surah's last ayah.
#[derive(Debug, Clone, PartialEq)]
pub struct PriorRange {
    pub ranges: Vec<(AyahRef, AyahRef)>,
    pub weight: f64,
}

/// `passage?: { from: WordRef, to: WordRef }`: the declared passage's first and last words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackerPassage {
    pub from: WordRef,
    pub to: WordRef,
}

/// `hypotheses?: boolean | HypothesisOptions`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HypothesesSetting {
    /// `false`.
    Off,
    /// `true`.
    On,
    Options(HypothesisOptions),
}

/// Upstream's `TrackerOptions`; `None` is "not set" (upstream's `undefined`), which takes the documented default.
#[derive(Debug, Clone, Default)]
pub struct TrackerOptions {
    pub mode: Option<TrackerMode>,
    /// Grams occurring more often than this carry too little location information to vote. Default 5000.
    pub max_gram_occurrences: Option<usize>,
    /// Default 64.
    pub max_candidates: Option<usize>,
    /// Fit: a candidate fits only with PER at most this. Default 0.35.
    pub max_per: Option<f64>,
    /// Fit: and weighted cost per observed phoneme at most this. Default [`MISFIT_MAX_COST`].
    pub max_cost: Option<f64>,
    /// Evidence: `locked` needs at least this many observed phonemes. Default 10.
    pub min_phonemes: Option<usize>,
    /// Evidence: and a span of at least this many words. Default 2.
    pub min_words: Option<usize>,
    /// Separation: `locked` needs the best distinct candidate to trail by `max(minSeparation, separationScale / n)`
    /// plain edits for `n` observed phonemes, so short clips need a wider margin. Defaults [`COMMIT_MIN_SEPARATION`]
    /// and [`COMMIT_SEPARATION_SCALE`].
    pub min_separation: Option<f64>,
    pub separation_scale: Option<f64>,
    /// `locked` also needs the top candidate's confidence at least this; a unique but poor fit stays `acquiring`.
    /// Default 0.08.
    pub min_lock_confidence: Option<f64>,
    /// Bonus for the intended or filename ayah (full) and its neighbours (half). Bounded so it can't override fit or
    /// separation.
    pub prior: Option<Prior>,
    pub prior_range: Option<PriorRange>,
    /// Memorization: the declared passage's first and last words. In global search it wins any tie it is part of: a
    /// candidate outside it that scores within the commit margin of the best candidate inside it is dropped, so a shared
    /// opening (al-Fatiha's with 10:10 and 39:75) locks on the passage, and a passage starting at 1:1 keeps the basmala
    /// as text. A candidate outside that clearly fits better still wins. With `refinements.declared_start` (default on
    /// in memorization mode) the first lock can also come directly from its opening, and `refinements.passage_window`
    /// bounds local-search jumps to the passage.
    pub passage: Option<TrackerPassage>,
    /// Once locked, a distant location must hold a global lock for this many consecutive observed phonemes before the
    /// tracker jumps there. Default 8.
    pub jump_phonemes: Option<usize>,
    /// Non-Quran phrases to recognise and skip in a stream. A basmala outside 1:1 and 27:30 is skipped too, and then
    /// favours surah openings. Skipping only acts on earlier pushes, so a single-push clip is unaffected.
    pub phrases: Option<PhraseAsset>,
    /// Attach shortlist, state transition and alignment path to every position event.
    pub trace: bool,
    /// Streaming: before the first lock, run global search once per this much audio on a fixed grid of evidence time
    /// rather than once per push. How often a stream is searched decides how short a prefix can lock, so with this set
    /// the events don't depend on how the caller chunks evidence. Default: once per push (offline locate of a whole
    /// clip).
    pub acquire_ms: Option<f64>,
    /// Tilawa-v2: retain the top-K competing hypotheses across ambiguous (mutashabihat) phrases and resolve one early
    /// once the continuation picks it (see [`Hypotheses`]). Ambiguous events then list them in `hypotheses`. Default on
    /// with a `ref-v3` index, off otherwise; `Off` turns it off.
    pub hypotheses: Option<HypothesesSetting>,
    /// Tilawa-v2: ranking cost, in `UNIT`s, for each heard `|` word boundary a candidate's alignment puts inside a word.
    /// Used only when the evidence carries boundaries. Default `UNIT / 4`.
    pub boundary_cost: Option<f64>,
    /// The tracker's refinements of rc.1's rules ([`TrackerRefinements`]): declared-start and tracker-lock rules are on
    /// unless set `false`.
    pub refinements: Option<TrackerRefinements>,
}

/// Refinements of the 1.0.0-rc.1 tracker's rules. All on by default (set `false` to turn off):
/// - Declared-start rules (memorization mode): `declared_start`, `declared_lead_in`, `declared_move`,
///   `no_lost_before_lock`, `passage_window`.
/// - Tracker-lock rules: `consonant_confirm`, `rival_hold`, `restart_no_entry`.
///
/// Off, a field keeps the rule it replaces, so each can be measured alone. The long account of each rule is upstream's
/// (`TrackerRefinements` in `tracker.ts`); the short form:
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackerRefinements {
    /// Memorization: the take's first words, from the declared passage (`passage`): before the first lock, the speech
    /// from each onset is also aligned against the passage's opening, which may lock once it fits as a landing must,
    /// over `DECLARED_MIN` phonemes, with every ayah's opening in the mushaf as a rival (see upstream).
    pub declared_start: bool,
    /// Memorization, with `declared_start`: every word of the lead-in tail (the declared ayah's words before the declared
    /// word, and the `LEAD_AYAHS` ayahs before it) is a rival of the declared opening as an ayah's opening is.
    pub declared_lead_in: bool,
    /// Memorization, with `declared_start`: when the lock on the declared opening is let go because another ayah's
    /// opening fits better by an edit and that rival lies near the passage, the lock moves to it.
    pub declared_move: bool,
    /// Memorization: no `lost` before the place is first found. Until the first lock an assessment that fits nowhere is
    /// reported `acquiring`; the tracker's own state is unchanged. The take's final event still reports `lost` when the
    /// place was never found.
    pub no_lost_before_lock: bool,
    /// One syllable heard on weak evidence is not yet the word: a later word of the run entered on weak evidence that
    /// another word's opening fits as well shows once two of its consonants were heard as written.
    pub consonant_confirm: bool,
    /// A misheard opening that fits a word further on does not advance the run: the word waits until `RIVAL_MATCHES` of
    /// its phonemes were heard as written.
    pub rival_hold: bool,
    /// Memorization: no jump out of the declared passage (`passage`). While the local search's position is inside the
    /// passage, none of its jumps lands past the passage's end.
    pub passage_window: bool,
    /// A restart is not a surah entry. A jump back to the first word of the surah the local search is in costs a plain
    /// jump.
    pub restart_no_entry: bool,
}

impl Default for TrackerRefinements {
    /// Upstream's `{}`: every refinement on.
    fn default() -> Self {
        TrackerRefinements {
            declared_start: true,
            declared_lead_in: true,
            declared_move: true,
            no_lost_before_lock: true,
            consonant_confirm: true,
            rival_hold: true,
            passage_window: true,
            restart_no_entry: true,
        }
    }
}

const MAX_BASMALA_PER: f64 = 0.25;
/// The largest prior bonus, in `UNIT`s; below `minSeparation` so a prior alone never separates.
const MAX_PRIOR_BONUS: f64 = UNIT / 2.0;
/// Nats of CTC likelihood, relative to the decoded sequence, that cost as much as one plain edit.
const NATS_PER_EDIT: f64 = 3.0;
/// Posteriors are rejected when fewer decoded phonemes than this appear in the top-k over their frames.
const MIN_LISTED: f64 = 0.5;
/// While acquiring, at most this many earlier phonemes are kept when a new chunk arrives. The chunk itself is always
/// searched whole, so a single-push clip is unaffected; streamed acquisitions longer than this depend on chunking.
const MAX_HISTORY: usize = 96;
/// Local recent cost, in plain edits per phoneme, above which global search runs alongside local tracking.
const WEAK_COST: f64 = 0.3;
/// Phonemes before the weakness was noticed that the global search also sees: recent cost lags the deviation.
const LOOKBACK: usize = 6;
/// Global search while weak or after `lost` looks at only the latest this many phonemes.
const WINDOW: usize = 48;
/// While weak: hold the anchor once the window (lookback included) holds this many phonemes, nothing fits globally and
/// local cost exceeds `maxCost`. `lost` follows only when that search locks off the anchor.
const LOST_AFTER: usize = 24;
/// A global lock within this many ayahs of the local bookmark is the local search's to follow, not a jump.
const NEAR_AYAHS: i64 = 2;
/// refinements.declaredLeadIn, refinements.declaredMove: the ayahs before the declared ayah a reciter may lead in from,
/// reading into the passage: as many as `NEAR_AYAHS`, the ayahs past the passage a rival near it may open.
const LEAD_AYAHS: i64 = NEAR_AYAHS;
/// Phonemes by which recent cost lags a deviation: half the local search's recent-cost window.
const WEAK_LAG: usize = 8;
/// A new local run shows once its last this many phonemes cost at most `CONFIRM_COST` plain edits each on average.
const CONFIRM: usize = 3;
const CONFIRM_COST: f64 = 0.34;
/// refinements.declaredStart: the declared opening locks once this many phonemes were heard (leading phrases set aside),
/// or its whole first word when that is shorter, and never on fewer than `CONFIRM`.
const DECLARED_MIN: usize = 5;
/// refinements.declaredStart: the reference a fit of an opening reads, from the opening on (as `fitAt`).
const FIT_REACH: usize = 2 * WINDOW;
/// refinements.declaredStart: a rival opening is in play while its fit of the speech is less than this much worse than
/// the declared opening's: half an edit, so an opening a held length away is in play, and one an edit away is told apart.
const DISTINCT: f64 = UNIT / 2.0;
/// refinements.declaredMove: `rivalAhead`'s answer while near rivals fit the speech alike: the contest stays open.
const HELD: i64 = -2;
/// Phonemes of a word heard as written that count it as heard (all of a shorter word's), as the checker counts a visit
/// as reciting a word (`counts` in checker.ts: two of its phonemes consumed, all of a shorter word's).
const ADVANCE_MATCHES: usize = 2;
/// refinements.consonantConfirm: consonants of a later word of the run heard as written before it shows (all of a word
/// with fewer). Two, as `ADVANCE_MATCHES` counts two sounds for a visit to count as reciting a word, but consonants.
const CONFIRM_CONSONANTS: usize = ADVANCE_MATCHES;
/// refinements.rivalHold: phonemes of the word heard as written after which the run's order wins over a rival that
/// still fits as well (all of a shorter word's). Four: two syllables.
const RIVAL_MATCHES: usize = 2 * CONFIRM_CONSONANTS;
/// refinements.consonantConfirm: below this decoder confidence, the first phoneme heard after a pause may be a breath or
/// a stray sound rather than speech, making the entry into a word weak evidence.
const BREATH_CONFIDENCE: f64 = 0.6;
/// After a skipped takbir, al-Fatiha's opening gets this bonus: in prayer each rak'ah restarts with it, and its al-hamd
/// opening is shared with five other passages, so the half-edit `prior` bonus couldn't separate it.
const FATIHA_BONUS: f64 = 2.0 * UNIT;
/// A phrase is heard when it aligns to the latest phonemes at most this weighted cost per phrase phoneme.
const PHRASE_MAX_COST: f64 = 0.3;
/// While locked, a heard phrase is skipped only if local search fit it this badly, per phoneme: else it's Quran text.
const PHRASE_LOCAL_COST: f64 = 0.25;
/// Phonemes kept for phrase detection; longer than any phrase as recited.
const HEARD: usize = 64;
/// A phrase in progress holds off locking once this many of its phonemes, and this share of it, are heard. Shorter
/// prefixes ("Allahu" of the takbir) are everyday Quran text.
const PHRASE_PREFIX: i64 = 12;
/// A restart in progress holds off locking once this many phonemes restate the window's start.
const RESTART_PREFIX: i64 = 6;
/// Repeated blocks this long, at most this weighted cost per phoneme apart, collapse to one copy in a stream.
const MIN_REPEAT: i64 = 8;
const MAX_REPEAT: usize = 40;
const REPEAT_MAX_COST: f64 = 0.15;

/// Mushaf order of two words.
fn ref_order(a: &WordRef, b: &WordRef) -> Ordering {
    (a.surah, a.ayah, a.word).cmp(&(b.surah, b.ayah, b.word))
}

/// `ayahCompare(a, b)` against an [`AyahRef`] (`a.surah - b.surah || a.ayah - b.ayah`).
fn ayah_compare(a: &WordRef, b: &AyahRef) -> f64 {
    let d = f64::from(a.surah) - b.surah;
    if d != 0.0 && !d.is_nan() { d } else { f64::from(a.ayah) - b.ayah }
}

/// Local recent cost above this, in plain edits per phoneme, is the misfit that starts a hold.
pub const MISFIT_MAX_COST: f64 = 0.35;
/// Commit separation, in plain edits: `max(COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE / n)`.
pub const COMMIT_MIN_SEPARATION: f64 = 1.0;
pub const COMMIT_SEPARATION_SCALE: f64 = 30.0;

/// The lock's commit margin for `n` observed phonemes, in plain edits. Pass [`COMMIT_MIN_SEPARATION`] and
/// [`COMMIT_SEPARATION_SCALE`] for upstream's defaults.
pub fn commit_margin(n: f64, min_separation: f64, separation_scale: f64) -> f64 {
    js::max(min_separation, separation_scale / js::max(1.0, n))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IssueDropFit {
    pub n: usize,
    /// Weighted cost per observed phoneme, in plain edits.
    pub unedited: f64,
    pub edited: f64,
    /// Plain edits by which the edited anchor beats the written one.
    pub gain: f64,
    /// [`commit_margin`] for this span.
    pub margin: f64,
    pub explains: bool,
}

/// Cost of aligning every heard phoneme to a substring of `reference`, starting at its first phoneme, in `UNIT`s.
/// The same weighted word costs as local tracking (`sub_cost`, `insertion_cost`, `deletion_cost`).
pub fn anchor_fit_cost(reference: &[char], heard: &[char]) -> Option<f64> {
    if reference.is_empty() || heard.is_empty() {
        return None;
    }
    let fit = align_substring(reference, 0, reference.len(), heard, |offset| offset == 0, &AlignOptions { conf: None, strict_start: true });
    fit.map(|f| f.cost)
}

/// Whether applying an issue's edit to the anchor text explains a misfit. `written` is the anchor from the issue
/// through the drop; `edited` is that text with the issue's own edit applied; `heard` is the phonemes between them.
/// The edited fit must beat the unedited fit by the commit margin and fall below the misfit cost. No new threshold.
/// Upstream's defaults: `max_cost` [`MISFIT_MAX_COST`], `min_separation` [`COMMIT_MIN_SEPARATION`],
/// `separation_scale` [`COMMIT_SEPARATION_SCALE`].
pub fn issue_drop_fit(written: &[char], edited: &[char], heard: &[char], max_cost: f64, min_separation: f64, separation_scale: f64) -> Option<IssueDropFit> {
    let unedited_cost = anchor_fit_cost(written, heard)?;
    let edited_cost = anchor_fit_cost(edited, heard)?;
    let n = heard.len();
    let gain = (unedited_cost - edited_cost) / UNIT;
    let margin = commit_margin(n as f64, min_separation, separation_scale);
    let unedited = unedited_cost / UNIT / n as f64;
    let edited_per = edited_cost / UNIT / n as f64;
    Some(IssueDropFit { n, unedited, edited: edited_per, gain, margin, explains: gain >= margin && edited_per < max_cost })
}

/// An added word's heard phones deleted, the phones after them kept. `heard` is the issue through the drop;
/// `kept` is `heard` without the inserted span. The margin is the commit margin of the full span, so a short
/// tail is not asked to clear the margin a longer one would. Same word costs as [`issue_drop_fit`], same defaults.
pub fn insertion_drop_fit(reference: &[char], heard: &[char], kept: &[char], max_cost: f64, min_separation: f64, separation_scale: f64) -> Option<IssueDropFit> {
    if reference.is_empty() || heard.is_empty() || kept.is_empty() {
        return None;
    }
    let unedited_cost = anchor_fit_cost(reference, heard)?;
    let edited_cost = anchor_fit_cost(reference, kept)?;
    let n = heard.len();
    let gain = (unedited_cost - edited_cost) / UNIT;
    let margin = commit_margin(n as f64, min_separation, separation_scale);
    let unedited = unedited_cost / UNIT / n as f64;
    let edited_per = edited_cost / UNIT / n as f64;
    Some(IssueDropFit { n, unedited, edited: edited_per, gain, margin, explains: gain >= margin && edited_per < max_cost })
}

#[derive(Debug, Clone, PartialEq)]
pub struct DestinationWord {
    /// Phonemes of the destination word this span aligned to.
    pub destination: Vec<char>,
    /// Heard phonemes the destination alignment gave that word.
    pub heard: Vec<char>,
}

/// `{ count, total }` of [`relocation_support`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelocationSupport {
    pub count: usize,
    pub total: f64,
}

/// Heard words that fit a relocation's destination better than the anchor continuation with exactly one
/// inserted heard word, by the commit margin. A word the insertion hypothesis also fits, such as the anchor's
/// own next word, counts zero. `total` is the winning hypothesis's cost, in `UNIT`s, so callers can prefer the
/// anchor start the hypothesis actually explains. Upstream's defaults: `min_separation` [`COMMIT_MIN_SEPARATION`],
/// `separation_scale` [`COMMIT_SEPARATION_SCALE`].
pub fn relocation_support(anchor_words: &[Vec<char>], heard: &[DestinationWord], min_separation: f64, separation_scale: f64) -> Option<RelocationSupport> {
    let words: Vec<&DestinationWord> = heard.iter().filter(|h| !h.heard.is_empty() && !h.destination.is_empty()).collect();
    if words.is_empty() || anchor_words.is_empty() {
        return None;
    }
    let mut best: Option<RelocationSupport> = None;
    for ins in 0..words.len() {
        let mut ai = 0;
        let mut total = 0.0;
        let mut count = 0;
        let mut placed = true;
        for (i, h) in words.iter().enumerate() {
            let dest = anchor_fit_cost(&h.destination, &h.heard);
            let mut hyp: Option<f64> = None;
            if i == ins {
                let mut c = 0.0;
                for &ch in &h.heard {
                    c += insertion_cost(&[], 0, ch, None);
                }
                hyp = Some(c);
            } else if ai < anchor_words.len() {
                hyp = anchor_fit_cost(&anchor_words[ai], &h.heard);
                ai += 1;
            }
            let (Some(dest), Some(hyp)) = (dest, hyp) else {
                placed = false;
                break;
            };
            // The commit margin widens on a short span. A word the destination reads exactly is already that sure, so it
            // counts once it leads by the margin's floor; a partial or imperfect reading has to clear the wide margin, which
            // is what keeps a shared word heard in part from voting.
            let gain = (hyp - dest) / UNIT;
            let margin = commit_margin(h.heard.len() as f64, min_separation, separation_scale);
            if gain >= margin || (dest == 0.0 && gain >= min_separation) {
                count += 1;
            }
            total += hyp;
        }
        if placed && best.is_none_or(|b| total < b.total) {
            best = Some(RelocationSupport { count, total });
        }
    }
    best
}

/// What the tracker is fed from one chunk of listener evidence, in the product and in every bench alike: phonemes only.
pub fn tracker_input(evidence: &PhonemeEvidence) -> PhonemeEvidence {
    PhonemeEvidence { posteriors: None, ..evidence.clone() }
}

/// The live session and lab replay first search on the same one-second grid.
pub const TRACKER_ACQUIRE_MS: f64 = 1000.0;

/// `Tracker` in upstream's interface: `push(evidence)` and `end()`. [`create_tracker`] makes one.
///
/// A thrown `EvidenceError` is the `Err` of `push`; the tracker's state is whatever upstream's would be after the throw.
pub fn create_tracker(index: Arc<ReferenceIndex>, options: TrackerOptions) -> Tracker {
    Tracker::new(index, options)
}

// ---------------------------------------------------------------------------------------------------------------------
// Internal types.
// ---------------------------------------------------------------------------------------------------------------------

/// An aligned phoneme's frames and decoder confidence.
#[derive(Debug, Clone, Copy)]
struct Frame {
    start: i64,
    end: i64,
    conf: f64,
}

/// `HeardAt`: an aligned phoneme's frames and decoder confidence, by its index in the aligned string (`None` outside it).
#[derive(Clone, Copy)]
enum HeardAt<'a> {
    /// `observedAt`: the observed phonemes.
    Observed,
    /// `(j) => frames[base + j]`.
    Frames { frames: &'a [Frame], base: usize },
}

#[derive(Debug, Clone)]
struct Match {
    offset: usize,
    length: usize,
    /// Weighted cost in `UNIT`s.
    cost: f64,
    per: f64,
    votes: f64,
    path: Vec<AlignmentOp>,
    basmala: bool,
    /// The decoded alignment cost, kept when posteriors replace `cost` for ranking.
    decoded_cost: Option<f64>,
    /// With `basmala`: observed phonemes before this index are the prefix, which costs `prefix_cost`.
    prefix_end: Option<usize>,
    prefix_cost: Option<f64>,
}

impl Match {
    fn plain(offset: usize, length: usize, cost: f64, per: f64, votes: f64, path: Vec<AlignmentOp>) -> Match {
        Match { offset, length, cost, per, votes, path, basmala: false, decoded_cost: None, prefix_end: None, prefix_cost: None }
    }
}

fn op_ref_at(o: &AlignmentOp) -> Option<usize> {
    match o {
        AlignmentOp::Match { ref_at, .. } | AlignmentOp::Sub { ref_at, .. } | AlignmentOp::Del { ref_at, .. } => Some(*ref_at),
        AlignmentOp::Ins { .. } => None,
    }
}

fn is_ins(o: &AlignmentOp) -> bool {
    matches!(o, AlignmentOp::Ins { .. })
}

fn is_del(o: &AlignmentOp) -> bool {
    matches!(o, AlignmentOp::Del { .. })
}

fn is_match(o: &AlignmentOp) -> bool {
    matches!(o, AlignmentOp::Match { .. })
}

/// `{...o, obsAt: o.obsAt + k}` for every op but a deletion.
fn shift_obs(o: &AlignmentOp, k: usize) -> AlignmentOp {
    match o {
        AlignmentOp::Match { ref_, ref_at, obs_at } => AlignmentOp::Match { ref_: *ref_, ref_at: *ref_at, obs_at: obs_at + k },
        AlignmentOp::Sub { ref_, obs, ref_at, obs_at } => AlignmentOp::Sub { ref_: *ref_, obs: *obs, ref_at: *ref_at, obs_at: obs_at + k },
        AlignmentOp::Ins { obs, obs_at } => AlignmentOp::Ins { obs: *obs, obs_at: obs_at + k },
        AlignmentOp::Del { .. } => o.clone(),
    }
}

/// `indexOf(needle, from)` on a phoneme string.
fn index_of(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    let from = from.min(hay.len());
    if needle.is_empty() {
        return Some(from);
    }
    if needle.len() > hay.len() {
        return None;
    }
    let last = hay.len() - needle.len();
    let first = needle[0];
    let mut at = from;
    while at <= last {
        if hay[at] == first && hay[at..at + needle.len()] == *needle {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn string_of(c: &[char]) -> String {
    c.iter().collect()
}

#[derive(Debug, Clone)]
struct Scored {
    m: Match,
    score: f64,
}

/// What `assess` needs to rebuild its trace when asked (see the module note): the data the closure captured.
#[derive(Debug, Clone)]
struct AssessTrace {
    scored: Vec<Match>,
    to: TrackerState,
    top: Option<Match>,
    lead_top: f64,
    required: f64,
    heard_boundaries: Option<HashSet<usize>>,
}

/// An upstream `trace: (from) => TrackerTrace` closure.
#[derive(Debug, Clone)]
enum TraceFn {
    /// `quietTrace(from, to, shortlist)`.
    Quiet { to: TrackerState, shortlist: Vec<TraceCandidate> },
    Assess(Box<AssessTrace>),
}

impl TraceFn {
    fn quiet(to: TrackerState) -> TraceFn {
        TraceFn::Quiet { to, shortlist: Vec::new() }
    }
}

struct Decision {
    event: PositionEvent,
    lock: Option<Match>,
    trace: AssessTrace,
    top: Option<Match>,
}

struct Assessment {
    event: PositionEvent,
    lock: Option<Match>,
    top: Option<Match>,
    trace: TraceFn,
}

struct AssessCtx {
    n: usize,
    required: f64,
    heard_boundaries: Option<HashSet<usize>>,
}

/// `{ offset, text }` of an ayah opening, for the order `ayahOpenings` sorts them in.
type Openings = Arc<Vec<usize>>;

#[derive(Debug)]
struct Twin {
    span: SlotSpan,
    member_start: usize,
    end_phone: usize,
    buf: Vec<char>,
}

#[derive(Debug)]
struct Excursion {
    home: usize,
    dest: usize,
    length: usize,
    entry: usize,
    phones: Vec<char>,
    trimmed: bool,
}

#[derive(Debug, Clone)]
struct PhraseEntry {
    name: String,
    p: Arc<[char]>,
}

/// refinements.declaredStart: for each onset, the fits its speech (leading phrases set aside, from `cut`) grows a
/// phoneme at a time: the declared opening, each phrase, and each rival opening tried so far. They start over when the
/// leading phrases set aside change.
#[derive(Debug)]
struct OnsetFits {
    cut: usize,
    declared: GrowingFit,
    phrases: Vec<GrowingFit>,
    rivals: HashMap<usize, GrowingFit>,
    /// The speech before the next onset is not the opening (decided once that onset exists).
    other: Option<bool>,
}

/// refinements.declaredStart: an onset's fits and its speech, while rivals are in play.
#[derive(Debug)]
struct OpeningContest {
    fits: OnsetFits,
    text: Vec<char>,
    /// The frames each phoneme of `text` was heard in, with its confidence.
    frames: Vec<Frame>,
    /// The last of the declared opening's words that may show: as far as every rival in play shares them.
    shows: i64,
    /// The words the page showed since the lock (refinements.declaredMove): a move withdraws only these.
    lit: BTreeSet<i64>,
    /// Near rivals fit the speech alike (refinements.declaredMove): the contest is held open.
    held: bool,
}

struct DeclaredLock {
    m: Match,
    n: usize,
    base: usize,
    contest: Option<OpeningContest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rejudge {
    After,
    On,
}

struct Bounds {
    to: usize,
    ph_from: usize,
    ph_to: usize,
}

/// Grows a fit with the onset's speech `text` and gives its cost, stopping early once the cost reaches `bar`: the cost of
/// all the speech is then at least that.
fn grow(fit: &mut GrowingFit, text: &[char], bar: f64) -> Option<f64> {
    let n = text.len();
    let mut cost = fit.cost();
    while fit.heard() < n {
        match cost {
            None => return None,
            Some(c) if c >= bar => return cost,
            _ => {}
        }
        fit.push(text[fit.heard()]);
        cost = fit.cost();
    }
    fit.cost()
}

/// An event repeated (a hold, the take's end): what it withdrew was withdrawn when it was first sent.
fn settled(event: &PositionEvent) -> PositionEvent {
    let mut e = event.clone();
    e.withdrawn = None;
    e
}

/// `bare`'s fields: the event without `spanHold`, `timeMs`, `trace` and `withdrawn`, as JSON.
fn bare(event: &PositionEvent) -> serde_json::Value {
    let mut v = serde_json::to_value(event).expect("a position event serializes");
    if let Some(o) = v.as_object_mut() {
        for k in ["spanHold", "timeMs", "trace", "withdrawn"] {
            o.remove(k);
        }
    }
    v
}

/// The words a locked page `event` shows join the contest's (`OpeningContest.lit`).
fn page_lit(index: &ReferenceIndex, contest: &mut OpeningContest, event: &PositionEvent) {
    let c = if event.state == TrackerState::Locked { event.observed.first() } else { None };
    let Some(c) = c else { return };
    let to = word_of(index, &c.word);
    let mut wi = word_of(index, &c.span.start) as i64;
    while wi >= 0 && wi <= to as i64 {
        contest.lit.insert(wi);
        wi = spoken_step_in(index, wi, 1);
    }
}

/// Word index of `r` (the words are in the mushaf's order).
fn word_of(index: &ReferenceIndex, r: &WordRef) -> usize {
    let (mut lo, mut hi) = (0usize, index.words.len() - 1);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if ref_order(&index.words[mid].word_ref(), r) == Ordering::Less {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn spoken_step_in(index: &ReferenceIndex, wi: i64, dir: i64) -> i64 {
    if wi < 0 {
        return -1;
    }
    let mut k = wi + dir;
    while k >= 0 && (k as usize) < index.words.len() {
        let w = &index.words[k as usize];
        if w.end > w.start {
            return k;
        }
        k += dir;
    }
    -1
}

/// refinements.declaredStart: every ayah's opening (the first phoneme of its first spoken word), sorted by the reference
/// text a fit of it reads, as `fitBounds` walks them: the rivals of a declared opening.
fn ayah_openings(index: &ReferenceIndex) -> Vec<usize> {
    let mut openings: Vec<(usize, Vec<char>)> = Vec::new();
    let mut last: Option<(u32, u32)> = None;
    for w in &index.words {
        if w.end <= w.start || last == Some((w.surah, w.ayah)) {
            continue;
        }
        last = Some((w.surah, w.ayah));
        let to = (w.start + FIT_REACH).min(index.phonemes.len());
        openings.push((w.start, index.phonemes[w.start..to].to_vec()));
    }
    openings.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    openings.into_iter().map(|o| o.0).collect()
}

pub struct Tracker {
    index: Arc<ReferenceIndex>,
    options: TrackerOptions,
    max_gram_occurrences: usize,
    max_candidates: usize,
    max_per: f64,
    max_cost: f64,
    min_phonemes: usize,
    min_words: usize,
    min_separation: f64,
    separation_scale: f64,
    min_lock_confidence: f64,
    jump_phonemes: usize,
    memorization: bool,
    /// The declared passage's first and last words as indices (`-1` when not found).
    passage: Option<(i64, i64)>,
    declared_lead_in: bool,
    declared_move: bool,
    no_lost_before_lock: bool,
    consonant_confirm: bool,
    rival_hold: bool,
    restart_no_entry: bool,
    /// refinements.passageWindow: the declared passage's first and last words, and its phonemes; `None` without one.
    bounds: Option<Bounds>,
    word_starts: HashSet<usize>,
    basmala: Vec<char>,
    fatiha_ayah2: usize,
    fatiha_rabbi: i64,
    local_tables: Arc<LocalIndex>,
    token_ids: HashMap<char, usize>,
    /// `ref-v3`: `|` is timing. It is split out of the phonemes and merged into blank in posterior rows.
    boundary_token: Option<char>,
    boundary_id: Option<usize>,
    boundary_cost: f64,
    /// Frames where a `|` run started, ascending; the latest few hundred.
    boundary_frames: Vec<i64>,
    hyps: Option<Hypotheses>,
    /// Only the first acquisition reranks with posteriors; dropped at lock, so later global searches are decoded-only.
    posteriors: Option<PosteriorFrames>,
    decoded_only: bool,
    with_posteriors: bool,
    frame_ms: Option<f64>,
    last_frame: i64,
    last: Option<PositionEvent>,
    /// Set once locked: from then on the tracker follows the reciter locally, phoneme by phoneme.
    local: Option<LocalSearch>,
    locked_on: Option<Match>,
    /// The event that reported the lock, kept with its trace until a local event replaces it.
    lock_event: Option<PositionEvent>,
    emitted_since_lock: bool,
    /// Local fit has degraded: global search over the latest phonemes runs alongside the local search.
    weak: bool,
    /// A distant global lock seen while weak, and for how many consecutive phonemes it has held.
    pending: Option<(Match, usize)>,
    /// After a misfit: global search over a rolling window, one phoneme at a time, until it locks again.
    reacquiring: bool,
    /// Lock kept while that search runs (see upstream).
    holding: Option<PositionEvent>,
    /// Set at the first lock. The onset veto applies only to that lock.
    ever_locked: bool,
    /// Slot-differing span the lock is inside, until its continuation picks a member.
    twin: Option<Twin>,
    /// A lock onto the other member of a parallel span (or an exact copy of the next ayah).
    excursion: Option<Excursion>,
    /// Holding and continuation resolution run only on the first lock, and only until that lock's position leaves
    /// every slot-differing span.
    arm: bool,
    /// Spans already resolved or given up at the lost timeout. Not watched again.
    twin_settled: HashSet<String>,
    all_spans: Vec<SlotSpan>,
    /// The end frame of the latest phoneme heard, whether it may be a breath, and the word the local search's run is in.
    heard_end: i64,
    breath: bool,
    run_word: i64,
    /// refinements.consonantConfirm: the run's word was entered on weak evidence (`weakEntry` in `localEvent`).
    weak_entry: bool,
    /// refinements.rivalHold: the word the local search's best path is in, and the phonemes heard since it entered it.
    word_heard: (i64, Vec<char>),
    /// Every phoneme until the first lock, untrimmed, so a first-lock veto can see back to the speech onset.
    raw: Vec<char>,
    raw_conf: Vec<f64>,
    /// Phones of `raw` consumed by a leading non-Quran phrase the streaming matcher already cut.
    onset_cut: usize,
    /// Memorization mode: the expected bookmark held in place after the reciter jumped away from it.
    frozen: Option<WordRef>,
    /// The expected bookmark from before local fit last turned weak.
    steady: Option<WordRef>,
    /// The expected bookmark after each recent phoneme.
    expected_history: Vec<Option<WordRef>>,
    /// The local search's cost for each of the last `CONFIRM` phonemes.
    step_costs: Vec<f64>,
    observed: Vec<char>,
    observed_conf: Vec<f64>,
    observed_frames: Vec<(i64, i64)>,
    phrase_list: Vec<PhraseEntry>,
    /// The latest phonemes, with the local search's cost for each and its state before each, for phrase detection.
    heard: Vec<char>,
    heard_cost: Vec<f64>,
    heard_state: Vec<Option<LocalSaved>>,
    /// While acquiring: observed phonemes up to here end with a phrase, to drop at the next push.
    phrase_cut: usize,
    surah_start: bool,
    basmala_heard: bool,
    fatiha_next: bool,
    /// Re-acquiring after a basmala ended a locked passage: where it ended, and phonemes since.
    after_basmala: Option<(WordRef, usize)>,
    takbir_heard: bool,
    /// A phrase was just skipped while locked: a boundary, so the next distant lock needn't wait for persistence.
    after_phrase: bool,
    pushes: usize,
    phrase_leads: RefCell<HashMap<String, usize>>,
    /// Phonemes of the current acquisition cell, held until a phoneme from a later cell shows the cell is complete.
    cell: Vec<DecodedPhoneme>,
    cell_at: i64,
    declared_offset: i64,
    opening_phrases: Vec<PhraseEntry>,
    longest_phrase: usize,
    declared_ayah: i64,
    declared_first: i64,
    declared_floor: usize,
    opening_contest: Option<OpeningContest>,
    rejudge: Option<Rejudge>,
    moved_start: i64,
    moved_word: i64,
    shared_words: HashMap<usize, usize>,
    lead_tail: Option<(usize, usize)>,
    lead_starts: Vec<usize>,
    near_end: i64,
    opening: Vec<char>,
    opening_frames: Vec<Frame>,
    onsets: Vec<usize>,
    onset_fits: Vec<Option<OnsetFits>>,
    opening_end: i64,
    openings: Option<Openings>,
}

impl Tracker {
    pub fn new(index: Arc<ReferenceIndex>, options: TrackerOptions) -> Tracker {
        let max_gram_occurrences = options.max_gram_occurrences.unwrap_or(5000);
        let max_candidates = options.max_candidates.unwrap_or(64);
        let max_per = options.max_per.unwrap_or(0.35);
        let max_cost = options.max_cost.unwrap_or(MISFIT_MAX_COST);
        let min_phonemes = options.min_phonemes.unwrap_or(10);
        let min_words = options.min_words.unwrap_or(2);
        let min_separation = options.min_separation.unwrap_or(COMMIT_MIN_SEPARATION);
        let separation_scale = options.separation_scale.unwrap_or(COMMIT_SEPARATION_SCALE);
        let min_lock_confidence = options.min_lock_confidence.unwrap_or(0.08);
        let jump_phonemes = options.jump_phonemes.unwrap_or(8);
        let memorization = options.mode == Some(TrackerMode::Memorization);
        let find_word = |r: &WordRef| index.words.iter().position(|w| w.surah == r.surah && w.ayah == r.ayah && w.word == r.word).map_or(-1, |i| i as i64);
        let passage = options.passage.map(|p| (find_word(&p.from), find_word(&p.to)));
        let refine = options.refinements.unwrap_or_default();
        let declared_start = memorization && refine.declared_start;
        let declared_lead_in = declared_start && refine.declared_lead_in;
        let declared_move = declared_start && refine.declared_move;
        let no_lost_before_lock = memorization && refine.no_lost_before_lock;
        let consonant_confirm = refine.consonant_confirm;
        let rival_hold = refine.rival_hold;
        let passage_window = memorization && refine.passage_window;
        let restart_no_entry = refine.restart_no_entry;
        let bounds = match passage {
            Some((from, to)) if passage_window && from >= 0 && to >= from => {
                let to = to as usize;
                let from = from as usize;
                Some(Bounds { to, ph_from: index.words[from].start, ph_to: index.words[to].end })
            }
            _ => None,
        };
        let word_starts: HashSet<usize> = index.words.iter().map(|w| w.start).collect();
        let fatiha: Vec<&super::reference::ReferenceWord> = index.words.iter().filter(|w| w.surah == 1 && w.ayah == 1).collect();
        let basmala: Vec<char> = index.phonemes[fatiha[0].start..fatiha.last().expect("1:1 has words").end].to_vec();
        let fatiha_ayah2 = index.words.iter().find(|w| w.surah == 1 && w.ayah == 2).expect("1:2 has words").start;
        let fatiha_rabbi = index.words.iter().position(|w| w.surah == 1 && w.ayah == 2 && w.word == 3).map_or(-1, |i| i as i64);
        let token_ids: HashMap<char, usize> = index.tokens.iter().enumerate().map(|(i, &t)| (t, i + 1)).collect();
        let boundary_token = index.boundary;
        let boundary_id = boundary_token.and_then(|b| token_ids.get(&b).copied());
        let hyps = match options.hypotheses {
            Some(HypothesesSetting::Off) => None,
            None if boundary_token.is_none() => None,
            Some(HypothesesSetting::Options(o)) => Some(Hypotheses::new(o)),
            _ => Some(Hypotheses::new(HypothesisOptions::default())),
        };
        let all_spans = slot_spans(&index).to_vec();
        let phrase_list: Vec<PhraseEntry> = match &options.phrases {
            Some(asset) => {
                let mut list: Vec<PhraseEntry> = asset
                    .phrases
                    .iter()
                    .map(|phrase| {
                        let raw: Vec<char> = phrase.p.chars().collect();
                        PhraseEntry { name: phrase.name.clone(), p: normalize_phonemes_for_reference(&raw, &index).into() }
                    })
                    .collect();
                // A declared al-Fatiha from 1:1 starts with the basmala as its own first ayah, not a phrase to skip.
                if !matches!(passage, Some((0, _))) {
                    list.push(PhraseEntry { name: "basmala".to_string(), p: basmala.clone().into() });
                }
                list
            }
            None => Vec::new(),
        };
        let local_tables = Arc::new(LocalIndex::new(&index));
        let declared_offset: i64 = match options.passage.map(|p| p.from) {
            Some(p) if declared_start => index
                .words
                .iter()
                .find(|x| x.surah == p.surah && x.ayah == p.ayah && x.word == p.word)
                .map_or(-1, |w| if w.end > w.start { w.start as i64 } else { -1 }),
            _ => -1,
        };
        // Phrases a reciter may say before the passage; a passage that opens al-Fatiha opens with the basmala itself.
        let opening_phrases: Vec<PhraseEntry> = if declared_offset == fatiha[0].start as i64 {
            phrase_list.iter().filter(|ph| ph.name != "basmala").cloned().collect()
        } else {
            phrase_list.clone()
        };
        let longest_phrase = opening_phrases.iter().map(|ph| ph.p.len()).max().unwrap_or(0);
        let declared_ayah: i64 = match options.passage.map(|p| p.from) {
            Some(p) if declared_offset >= 0 => {
                index.words.iter().find(|x| x.surah == p.surah && x.ayah == p.ayah && x.end > x.start).map_or(-1, |w| w.start as i64)
            }
            _ => -1,
        };
        let declared_first: i64 = if declared_offset < 0 { -1 } else { index.word_at(declared_offset as usize) as i64 };
        // refinements.declaredStart: the phonemes the declared opening locks on (`DECLARED_MIN`, or its whole first word
        // when that is shorter, never fewer than `CONFIRM`).
        let declared_floor = if declared_first < 0 {
            DECLARED_MIN
        } else {
            let w = &index.words[declared_first as usize];
            CONFIRM.max(DECLARED_MIN.min(w.end - w.start))
        };
        // refinements.declaredMove: the last word of the passage's surroundings: `NEAR_AYAHS` ayahs past the passage's
        // last ayah, in its surah.
        let near_end: i64 = match options.passage.map(|p| p.to) {
            Some(to) if declared_move => {
                let end = find_word(&to);
                if end < 0 {
                    -1
                } else {
                    let mut end = end as usize;
                    while end + 1 < index.words.len() && index.words[end + 1].surah == to.surah && i64::from(index.words[end + 1].ayah) <= i64::from(to.ayah) + NEAR_AYAHS {
                        end += 1;
                    }
                    end as i64
                }
            }
            _ => -1,
        };
        let mut t = Tracker {
            index: Arc::clone(&index),
            max_gram_occurrences,
            max_candidates,
            max_per,
            max_cost,
            min_phonemes,
            min_words,
            min_separation,
            separation_scale,
            min_lock_confidence,
            jump_phonemes,
            memorization,
            passage,
            declared_lead_in,
            declared_move,
            no_lost_before_lock,
            consonant_confirm,
            rival_hold,
            restart_no_entry,
            bounds,
            word_starts,
            basmala,
            fatiha_ayah2,
            fatiha_rabbi,
            local_tables,
            token_ids,
            boundary_token,
            boundary_id,
            boundary_cost: options.boundary_cost.unwrap_or(UNIT / 4.0),
            boundary_frames: Vec::new(),
            hyps,
            posteriors: None,
            decoded_only: false,
            with_posteriors: false,
            frame_ms: None,
            last_frame: 0,
            last: None,
            local: None,
            locked_on: None,
            lock_event: None,
            emitted_since_lock: false,
            weak: false,
            pending: None,
            reacquiring: false,
            holding: None,
            ever_locked: false,
            twin: None,
            excursion: None,
            arm: false,
            twin_settled: HashSet::new(),
            all_spans,
            heard_end: -1,
            breath: false,
            run_word: -1,
            weak_entry: false,
            word_heard: (-1, Vec::new()),
            raw: Vec::new(),
            raw_conf: Vec::new(),
            onset_cut: 0,
            frozen: None,
            steady: None,
            expected_history: Vec::new(),
            step_costs: Vec::new(),
            observed: Vec::new(),
            observed_conf: Vec::new(),
            observed_frames: Vec::new(),
            phrase_list,
            heard: Vec::new(),
            heard_cost: Vec::new(),
            heard_state: Vec::new(),
            phrase_cut: 0,
            surah_start: false,
            basmala_heard: false,
            fatiha_next: false,
            after_basmala: None,
            takbir_heard: false,
            after_phrase: false,
            pushes: 0,
            phrase_leads: RefCell::new(HashMap::new()),
            cell: Vec::new(),
            cell_at: 0,
            declared_offset,
            opening_phrases,
            longest_phrase,
            declared_ayah,
            declared_first,
            declared_floor,
            opening_contest: None,
            rejudge: None,
            moved_start: -1,
            moved_word: -1,
            shared_words: HashMap::new(),
            lead_tail: None,
            lead_starts: Vec::new(),
            near_end,
            opening: Vec::new(),
            opening_frames: Vec::new(),
            onsets: Vec::new(),
            onset_fits: Vec::new(),
            opening_end: -1,
            openings: None,
            options,
        };
        // refinements.declaredStart: the lead-in tail: the declared ayah's spoken words before the declared word, and
        // every spoken word of the `LEAD_AYAHS` ayahs before it, as word indices (`from` to the declared word), or none.
        // A reciter may begin a little before the passage, reading into it.
        t.lead_tail = if t.declared_first < 0 {
            None
        } else {
            let declared_first = t.declared_first as usize;
            let d = &index.words[declared_first];
            let mut from = declared_first;
            let mut ayahs: i64 = 0;
            let mut ayah = (d.surah, d.ayah);
            for wi in (0..declared_first).rev() {
                let w = &index.words[wi];
                if w.end <= w.start {
                    continue;
                }
                let at = (w.surah, w.ayah);
                if at != ayah {
                    ayahs += 1;
                    if ayahs > LEAD_AYAHS {
                        break;
                    }
                }
                ayah = at;
                from = wi;
            }
            Some((from, declared_first))
        };
        // refinements.declaredLeadIn: the first phoneme of every word of the lead-in tail inside its ayah: rivals of the
        // declared opening besides the ayah openings, which are rivals already.
        if t.declared_lead_in {
            if let Some((from, to)) = t.lead_tail {
                for wi in from..to {
                    if index.words[wi].end > index.words[wi].start && !t.opens_ayah(wi) {
                        t.lead_starts.push(index.words[wi].start);
                    }
                }
            }
        }
        t
    }

    /// A time in ms from the latest frame heard.
    fn now_ms(&self) -> f64 {
        self.last_frame as f64 * self.frame_ms.unwrap_or(0.0)
    }

    fn ref_(&self, i: usize) -> WordRef {
        let w = &self.index.words[i];
        WordRef { surah: w.surah, ayah: w.ayah, word: w.word }
    }

    fn is_word_start(&self, offset: usize) -> bool {
        self.word_starts.contains(&offset)
    }

    /// A pause between a phoneme that ends at frame `end` and one that starts at `start`: the checker's labelled gap.
    fn is_pause(&self, end: i64, start: i64) -> bool {
        match self.frame_ms {
            Some(ms) if ms > 0.0 => start - end - 1 >= min_gap_frames(ms),
            _ => false,
        }
    }

    fn validate(&self, e: &PhonemeEvidence) -> Result<(), EvidenceError> {
        let index = &self.index;
        if e.inventory != index.inventory_id {
            return Err(EvidenceError(format!("Evidence inventory \"{}\" does not match index inventory \"{}\"", e.inventory, index.inventory_id)));
        }
        if let Some(ms) = self.frame_ms {
            if e.frame_ms != ms {
                return Err(EvidenceError(format!("Frame stride changed from {} ms to {} ms within a session", js_num(ms), js_num(e.frame_ms))));
            }
        }
        for ph in &e.phonemes {
            if self.token_of(ph).is_none_or(|c| !index.tokens.contains(&c)) {
                return Err(EvidenceError(format!("Phoneme \"{}\" is not in inventory \"{}\"", ph.p, index.inventory_id)));
            }
        }
        if if e.posteriors.is_some() { self.decoded_only } else { self.with_posteriors } {
            return Err(EvidenceError("Every chunk in a session must carry posteriors, or none".to_string()));
        }
        let Some(p) = &e.posteriors else { return Ok(()) };
        let expected = p.n_frames * p.k as i64;
        if p.ids.len() as i64 != expected || p.probs.len() as i64 != expected {
            return Err(EvidenceError(format!("Posterior rows hold {} ids and {} probs, expected nFrames x k = {}", p.ids.len(), p.probs.len(), expected)));
        }
        let mut listed = 0usize;
        for ph in &e.phonemes {
            if ph.start < p.start_frame || ph.end >= p.start_frame + p.n_frames {
                return Err(EvidenceError(format!(
                    "Phoneme frames {}..{} fall outside posterior frames {}..{}; check the frame stride",
                    ph.start,
                    ph.end,
                    p.start_frame,
                    p.start_frame + p.n_frames - 1
                )));
            }
            let id = self.token_ids[&self.token_of(ph).expect("validated above")];
            let mut found = false;
            let mut f = ph.start;
            while f <= ph.end && !found {
                for c in 0..p.k {
                    if p.ids[((f - p.start_frame) * p.k as i64) as usize + c] == id {
                        found = true;
                    }
                }
                f += 1;
            }
            if found {
                listed += 1;
            }
        }
        if !e.phonemes.is_empty() && (listed as f64) < MIN_LISTED * e.phonemes.len() as f64 {
            return Err(EvidenceError(format!(
                "Only {} of {} decoded phonemes appear in their frames' top-k; posterior ids don't follow the inventory order",
                listed,
                e.phonemes.len()
            )));
        }
        Ok(())
    }

    /// The single token of a decoded phoneme (one `char` for the shipped inventories).
    fn token_of(&self, ph: &DecodedPhoneme) -> Option<char> {
        let mut it = ph.p.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    fn exact_scan(&self, query: &[char]) -> Vec<Match> {
        let mut found: Vec<Match> = Vec::new();
        let mut at = index_of(&self.index.phonemes, query, 0);
        while let Some(a) = at {
            if found.len() >= self.max_candidates {
                break;
            }
            let path: Vec<AlignmentOp> = query.iter().enumerate().map(|(k, &p)| AlignmentOp::Match { ref_: p, ref_at: k, obs_at: k }).collect();
            found.push(Match::plain(a, query.len(), 0.0, 0.0, 0.0, path));
            at = index_of(&self.index.phonemes, query, a + 1);
        }
        found
    }

    fn fuzzy_matches(&self, query: &[char], query_conf: &[f64]) -> Vec<Match> {
        let index = &self.index;
        if query.len() < index.gram_size {
            return self.exact_scan(query);
        }
        let mut votes: BTreeMap<i64, usize> = BTreeMap::new();
        for q in 0..=(query.len() - index.gram_size) {
            let mut key = ['\0'; super::reference::GRAM_SIZE];
            key.copy_from_slice(&query[q..q + index.gram_size]);
            let Some(hits) = index.grams.get(&key) else { continue };
            if hits.len() > self.max_gram_occurrences {
                continue;
            }
            for &pos in hits {
                let diagonal = (pos as i64 - q as i64).max(0);
                *votes.entry(diagonal).or_insert(0) += 1;
            }
        }
        // Every gram was too common to vote; fall back to a direct scan.
        if votes.is_empty() {
            return self.exact_scan(query);
        }

        // Learner insertions and deletions shift the diagonal, so nearby diagonals vote for one location.
        let slack = js::max(4.0, (query.len() as f64 * 0.25).ceil()) as i64;
        // Bins are centred on vote peaks with a fixed width: chaining nearby diagonals lets common grams join one bin
        // across the whole Quran on long clips.
        let diagonals: Vec<i64> = votes.keys().copied().collect();
        let mut prefix: Vec<usize> = vec![0];
        for d in &diagonals {
            prefix.push(prefix.last().unwrap() + votes[d]);
        }
        let first_at_least = |x: i64| -> usize {
            let (mut a, mut b) = (0usize, diagonals.len());
            while a < b {
                let mid = (a + b) >> 1;
                if diagonals[mid] < x {
                    a = mid + 1;
                } else {
                    b = mid;
                }
            }
            a
        };
        struct Windowed {
            k: usize,
            lo: i64,
            hi: i64,
            votes: usize,
        }
        let mut windowed: Vec<Windowed> = diagonals
            .iter()
            .enumerate()
            .map(|(k, &d)| {
                let a = first_at_least(d - slack);
                let b = first_at_least(d + slack + 1);
                Windowed { k, lo: diagonals[a], hi: diagonals[b - 1], votes: prefix[b] - prefix[a] }
            })
            .collect();
        windowed.sort_by(|x, y| y.votes.cmp(&x.votes).then(diagonals[x.k].cmp(&diagonals[y.k])));
        struct Bin {
            lo: i64,
            hi: i64,
            votes: usize,
            centre: i64,
        }
        let mut bins: Vec<Bin> = Vec::new();
        for c in &windowed {
            if bins.len() >= self.max_candidates {
                break;
            }
            let centre = diagonals[c.k];
            if bins.iter().any(|b| (b.centre - centre).abs() <= slack) {
                continue;
            }
            bins.push(Bin { lo: c.lo, hi: c.hi, votes: c.votes, centre });
        }

        let mut by_start: IndexMap<usize, Match> = IndexMap::new();
        for bin in &bins {
            let lo = (bin.lo - slack).max(0) as usize;
            let hi = ((bin.hi + query.len() as i64 + slack).min(index.phonemes.len() as i64)) as usize;
            let a = align_substring(&index.phonemes, lo, hi, query, |o| self.is_word_start(o), &AlignOptions { conf: Some(query_conf), strict_start: false });
            let Some(a) = a else { continue };
            if a.per > self.max_per {
                continue;
            }
            if let Some(prev) = by_start.get(&a.start) {
                if prev.cost <= a.cost {
                    continue;
                }
            }
            by_start.insert(a.start, Match::plain(a.start, a.end - a.start, a.cost, a.per, bin.votes as f64, a.path));
        }
        let mut out: Vec<Match> = by_start.into_values().collect();
        out.sort_by(|a, b| js::cmp_f64(a.cost, b.cost).then(a.offset.cmp(&b.offset)));
        out
    }

    /// Matches for the evidence, plus matches for what follows a leading basmala, which the index only holds as 1:1.
    fn locate(&self) -> Vec<Match> {
        let plain = self.fuzzy_matches(&self.observed, &self.observed_conf);
        let prefix = align_substring(&self.observed, 0, self.observed.len(), &self.basmala, |o| o == 0, &AlignOptions { conf: None, strict_start: true });
        let Some(prefix) = prefix else { return plain };
        if prefix.per > MAX_BASMALA_PER || self.observed.len() - prefix.end < self.index.gram_size {
            return plain;
        }
        let k = prefix.end;
        let after: Vec<Match> = self
            .fuzzy_matches(&self.observed[k..], &self.observed_conf[k..])
            .into_iter()
            // Basmala then 1:2 is just 1:1–1:2, which the plain search already found.
            .filter(|m| m.offset != self.fatiha_ayah2)
            .map(|m| Match {
                cost: m.cost + prefix.cost,
                basmala: true,
                prefix_end: Some(k),
                prefix_cost: Some(prefix.cost),
                path: m.path.iter().map(|o| if is_del(o) { o.clone() } else { shift_obs(o, k) }).collect(),
                ..m
            })
            .collect();
        let mut by_start: IndexMap<usize, Match> = IndexMap::new();
        for m in plain.into_iter().chain(after) {
            let replace = by_start.get(&m.offset).is_none_or(|k| k.cost > m.cost);
            if replace {
                by_start.insert(m.offset, m);
            }
        }
        let mut out: Vec<Match> = by_start.into_values().collect();
        out.sort_by(|a, b| js::cmp_f64(a.cost, b.cost).then(a.offset.cmp(&b.offset)));
        out
    }

    fn to_ids(&self, tokens: &[char]) -> Vec<usize> {
        collapse_held(tokens).iter().map(|t| self.token_ids[t]).collect()
    }

    /// Reranking cost: the CTC likelihood, over every frame of the evidence, of the candidate's alignment read as labels
    /// (reference tokens where it matches, substitutes or deletes; observed tokens where it inserts), relative to the
    /// decoded sequence. Insertions, a mid-word start and a basmala prefix add their decoded costs on top.
    fn posterior_cost(&self, frames: &PosteriorFrames, m: &Match, self_nll: f64) -> f64 {
        let from = self.observed_frames[0].0;
        let to = self.observed_frames.last().unwrap().1 + 1;
        let mut labels: Vec<char> = Vec::new();
        let prefix_end = if m.basmala { m.prefix_end.unwrap() } else { 0 };
        for j in 0..prefix_end {
            labels.push(self.observed[j]);
        }
        let mut edits = (if m.basmala { m.prefix_cost.unwrap() } else { 0.0 }) + (if self.is_word_start(m.offset) { 0.0 } else { MID_WORD_START });
        let token = |o: Option<&AlignmentOp>| -> Option<char> {
            match o {
                None => None,
                Some(AlignmentOp::Ins { obs, .. }) => Some(*obs),
                Some(AlignmentOp::Match { ref_, .. }) | Some(AlignmentOp::Sub { ref_, .. }) | Some(AlignmentOp::Del { ref_, .. }) => Some(*ref_),
            }
        };
        for (i, o) in m.path.iter().enumerate() {
            match o {
                AlignmentOp::Ins { obs, obs_at } => {
                    // An inserted held sound beside the same sound only lengthens it; the collapse drops it, so don't charge it.
                    let lengthens = is_held(*obs) && (labels.last() == Some(obs) || token(m.path.get(i + 1)) == Some(*obs));
                    if !lengthens {
                        edits += UNIT * self.observed_conf[*obs_at];
                    }
                    labels.push(*obs);
                }
                AlignmentOp::Match { ref_, .. } | AlignmentOp::Sub { ref_, .. } | AlignmentOp::Del { ref_, .. } => labels.push(*ref_),
            }
        }
        let nll = frames.nll(&self.to_ids(&labels), from, to, None, None);
        if !nll.is_finite() || !self_nll.is_finite() {
            return m.cost;
        }
        js::max(0.0, edits + ((nll - self_nll) * UNIT) / NATS_PER_EDIT)
    }

    fn norm_cost(&self, m: &Match) -> f64 {
        m.cost / UNIT / self.observed.len() as f64
    }

    /// Fit takes the better of the two costs: posteriors can rescue a mangled decode, but CTC charges held-sound length
    /// in full.
    fn fit_cost(&self, m: &Match) -> f64 {
        js::min(m.cost, m.decoded_cost.unwrap_or(m.cost)) / UNIT / self.observed.len() as f64
    }

    fn first_word(&self, m: &Match) -> usize {
        self.index.word_at(m.offset)
    }

    fn last_word(&self, m: &Match) -> usize {
        self.index.word_at(m.offset + m.length.saturating_sub(1))
    }

    fn to_candidate(&self, m: &Match, confidence: f64) -> PositionCandidate {
        let end = self.ref_(self.lock_word(m, HeardAt::Observed));
        PositionCandidate {
            word: end,
            span: WordSpan { start: self.ref_(self.first_word(m)), end },
            confidence,
            cost: self.norm_cost(m),
            per: m.per,
            prefix: if m.basmala { Some(Prefix::Basmala) } else { None },
        }
    }

    fn prior_bonus(&self, m: &Match) -> f64 {
        let index = &self.index;
        let first = &index.words[self.first_word(m)];
        let opening = first.word == 1 && (first.ayah == 1 || (first.surah == 1 && first.ayah == 2));
        let next_surah = match &self.after_basmala {
            Some((from, _)) if opening && first.ayah == 1 && first.surah == from.surah + 1 => MAX_PRIOR_BONUS,
            _ => 0.0,
        };
        let opening_bonus = (if self.surah_start && opening { MAX_PRIOR_BONUS } else { 0.0 }) + next_surah;
        // Only once the span reaches "rabbi": "al-hamdu lillahi" alone is also how 6:1, 18:1, 34:1 and 35:1 open.
        if self.fatiha_next && first.surah == 1 && first.word == 1 && first.ayah <= 2 && self.last_word(m) as i64 >= self.fatiha_rabbi {
            return FATIHA_BONUS;
        }
        let mut bonus = opening_bonus;
        if let Some(pr) = &self.options.prior_range {
            let inside = pr.ranges.iter().any(|(from, to)| {
                for i in self.first_word(m)..=self.last_word(m) {
                    let w = index.words[i].word_ref();
                    if ayah_compare(&w, from) >= 0.0 && ayah_compare(&w, to) <= 0.0 {
                        return true;
                    }
                }
                false
            });
            if inside {
                bonus = js::max(bonus, MAX_PRIOR_BONUS * js::min(1.0, js::max(0.0, pr.weight)));
            }
        }
        let Some(prior) = &self.options.prior else { return bonus };
        let mut best = 0.0;
        for i in self.first_word(m)..=self.last_word(m) {
            let w = &index.words[i];
            if f64::from(w.surah) != prior.surah {
                continue;
            }
            let d = (f64::from(w.ayah) - prior.ayah).abs();
            best = js::max(best, if d == 0.0 { 1.0 } else if d == 1.0 { 0.5 } else { 0.0 });
        }
        js::max(bonus, best * MAX_PRIOR_BONUS * js::min(1.0, js::max(0.0, prior.weight)))
    }

    /// Observed indices with a heard `|` between them and the phoneme before.
    fn boundary_obs(&self) -> HashSet<usize> {
        let mut out = HashSet::new();
        let mut j = 0;
        for k in 1..self.observed_frames.len() {
            let (a, b) = (self.observed_frames[k - 1].1, self.observed_frames[k].0);
            while j < self.boundary_frames.len() && self.boundary_frames[j] <= a {
                j += 1;
            }
            if j < self.boundary_frames.len() && self.boundary_frames[j] <= b {
                out.insert(k);
            }
        }
        out
    }

    /// `boundaryCost` per heard boundary the candidate aligns inside a word.
    fn boundary_penalty(&self, m: &Match, heard: &HashSet<usize>) -> f64 {
        let mut n = 0usize;
        for op in &m.path {
            if let AlignmentOp::Match { ref_at, obs_at, .. } | AlignmentOp::Sub { ref_at, obs_at, .. } = op {
                if heard.contains(obs_at) && !self.is_word_start(m.offset + ref_at) {
                    n += 1;
                }
            }
        }
        n as f64 * self.boundary_cost
    }

    /// Independent exact runs on either side of an edit can identify a passage even when a word is mangled.
    fn has_acquisition_flanks(&self, m: &Match, boundaries: &HashSet<usize>) -> bool {
        if !self.is_word_start(m.offset) {
            return false;
        }
        let (mut left, mut right, mut right_boundary) = (0usize, 0usize, false);
        for op in &m.path {
            if !is_match(op) {
                break;
            }
            left += 1;
        }
        if left < self.index.gram_size {
            return false;
        }
        for i in (left + 1)..m.path.len() {
            let op = &m.path[i];
            let AlignmentOp::Match { ref_at, obs_at, .. } = op else {
                right = 0;
                right_boundary = false;
                continue;
            };
            right += 1;
            right_boundary = right_boundary || (self.is_word_start(m.offset + ref_at) && boundaries.contains(obs_at));
            if right_boundary && right >= self.index.gram_size && left + right >= self.min_phonemes {
                return true;
            }
        }
        false
    }

    /// Phoneme offset where the ayah containing `offset` starts.
    fn ayah_origin(&self, offset: usize) -> usize {
        let index = &self.index;
        let mut i = index.word_at(offset.min(index.phonemes.len() - 1));
        let w = &index.words[i];
        while i > 0 {
            let prev = &index.words[i - 1];
            if prev.surah != w.surah || prev.ayah != w.ayah {
                break;
            }
            i -= 1;
        }
        index.words[i].start
    }

    /// Ayah start immediately before an ayah start, or -1 at the beginning of the mushaf.
    fn previous_ayah_origin(&self, origin: usize) -> i64 {
        let i = self.index.word_at(origin);
        if i == 0 {
            return -1;
        }
        self.ayah_origin(self.index.words[i - 1].start) as i64
    }

    /// Heard phonemes from the first Quran onset. Phrases the streaming matcher already cut are dropped via
    /// `onset_cut`; anything still leading is stripped with the same phrase alignment.
    fn onset_speech(&self) -> (Vec<char>, Vec<f64>) {
        let rest = &self.raw[self.onset_cut.min(self.raw.len())..];
        let cut = self.leading_phrases(rest, &self.phrase_list);
        let from = (self.onset_cut + cut).min(self.raw.len());
        (self.raw[from..].to_vec(), self.raw_conf[from.min(self.raw_conf.len())..].to_vec())
    }

    /// Where each phrase ends when it leads the speech `rest[0, hi)` (0 when it does not): `leadingPhrases` asks again
    /// with the same speech on every phoneme heard before the first lock, so the answers are kept (a bounded memo,
    /// cleared at each lock: `startLocal`).
    fn lead_end(&self, phrase: &[char], rest: &[char], hi: usize) -> usize {
        let key = format!("{}\u{0}{}", string_of(phrase), string_of(&rest[..hi]));
        if let Some(&known) = self.phrase_leads.borrow().get(&key) {
            return known;
        }
        // Same alignment as `hear`: the phrase is the query, any reference offset may start it, and the cost cap is
        // PHRASE_MAX_COST. Only a match that begins at the onset is a leading phrase.
        let n = phrase.len();
        let a = align_substring(rest, 0, hi, phrase, |_| true, &AlignOptions::default());
        let end = match &a {
            Some(a)
                if a.start == 0
                    && a.cost / UNIT / n as f64 <= PHRASE_MAX_COST
                    && a.path.iter().filter(|o| matches!(o, AlignmentOp::Match { obs_at, .. } if (*obs_at as i64) >= n as i64 - 2)).count() >= 2 =>
            {
                a.end
            }
            _ => 0,
        };
        let mut leads = self.phrase_leads.borrow_mut();
        if leads.len() >= 4096 {
            leads.clear();
        }
        leads.insert(key, end);
        end
    }

    /// How many leading phonemes of `text` are finished phrases of `list`, said one after another.
    fn leading_phrases(&self, text: &[char], list: &[PhraseEntry]) -> usize {
        let mut total = 0usize;
        let mut guard = 0;
        while guard < 6 && total < text.len() {
            let rest = &text[total..];
            let mut cut = 0usize;
            for phrase in list {
                let n = phrase.p.len();
                if n < 2 || rest.len() < 2 {
                    continue;
                }
                let end = self.lead_end(&phrase.p, rest, rest.len().min((n as f64 * 1.6).ceil() as usize + 4));
                if end > cut {
                    cut = end;
                }
            }
            if cut == 0 {
                break;
            }
            total += cut;
            guard += 1;
        }
        total
    }

    /// Alignment of every onset phone against the contiguous ayahs ending at this candidate. The run walks back an ayah
    /// at a time until it covers that speech, so a look-alike tail has to match the heard opening with its own
    /// preceding ayah.
    fn contiguous_run_cost(&self, m: &Match, speech: &[char], conf: &[f64]) -> f64 {
        let ref_end = self.index.phonemes.len().min(m.offset + m.length);
        if ref_end == 0 || speech.is_empty() {
            return f64::INFINITY;
        }
        let mut lo = self.ayah_origin(m.offset.min(ref_end - 1));
        let mut guard = 0;
        while ref_end as i64 - (lo as i64) < speech.len() as i64 && guard < 30 {
            let prev = self.previous_ayah_origin(lo);
            if prev < 0 || prev >= lo as i64 {
                break;
            }
            lo = prev as usize;
            guard += 1;
        }
        let opts = AlignOptions { strict_start: true, conf: if conf.len() == speech.len() { Some(conf) } else { None } };
        match align_substring(&self.index.phonemes, lo, ref_end, speech, |o| self.is_word_start(o), &opts) {
            Some(a) => a.cost,
            None => f64::INFINITY,
        }
    }

    /// Global search over the observed phonemes: the event it supports, the lock if any, and its trace.
    fn assess(&mut self) -> Assessment {
        let index = Arc::clone(&self.index);
        let frames = self.posteriors.take();
        let self_nll = match &frames {
            Some(f) => f.nll(&self.to_ids(&self.observed), self.observed_frames[0].0, self.observed_frames.last().unwrap().1 + 1, None, None),
            None => 0.0,
        };
        let located = self.locate();
        let matches: Vec<Match> = match &frames {
            Some(f) => located
                .into_iter()
                .map(|m| {
                    let cost = self.posterior_cost(f, &m, self_nll);
                    Match { cost, decoded_cost: Some(m.cost), ..m }
                })
                .collect(),
            None => located,
        };
        let heard_boundaries = if self.boundary_frames.is_empty() { None } else { Some(self.boundary_obs()) };
        let mut scored: Vec<Scored> = matches
            .into_iter()
            .map(|m| {
                let score = m.cost - self.prior_bonus(&m) + heard_boundaries.as_ref().map_or(0.0, |hb| self.boundary_penalty(&m, hb));
                Scored { m, score }
            })
            .collect();
        scored.sort_by(|a, b| js::cmp_f64(a.score, b.score).then(a.m.offset.cmp(&b.m.offset)));
        let mut distinct: Vec<usize> = Vec::new();
        for (i, c) in scored.iter().enumerate() {
            if !distinct.iter().any(|&k| same_location(&scored[k].m, &c.m)) {
                distinct.push(i);
            }
        }
        let mut fitting: Vec<usize> = distinct.into_iter().filter(|&i| scored[i].m.per <= self.max_per && self.fit_cost(&scored[i].m) <= self.max_cost).collect();

        let n = self.observed.len();
        let required = UNIT * js::max(self.min_separation, self.separation_scale / n as f64);
        if let Some((pf, pt)) = self.passage {
            let in_passage = |me: &Tracker, i: usize| me.last_word(&scored[i].m) as i64 >= pf && me.first_word(&scored[i].m) as i64 <= pt;
            if let Some(&best) = fitting.iter().find(|&&i| in_passage(self, i)) {
                let best_score = scored[best].score;
                fitting.retain(|&i| in_passage(self, i) || (scored[i].score - best_score).abs() >= required);
            }
        }
        let ctx = AssessCtx { n, required, heard_boundaries };
        let mut decision = self.decide(&scored, &fitting, false, &ctx);
        if let Some(hyps) = &mut self.hyps {
            let pool: Vec<HypothesisCandidate> = fitting
                .iter()
                .map(|&i| HypothesisCandidate { first_word: index.word_at(scored[i].m.offset), last_word: index.word_at(scored[i].m.offset + scored[i].m.length.saturating_sub(1)), score: scored[i].score })
                .collect();
            let resolved = hyps.update(&pool, required).resolved;
            let retained = hyps.retained().len();
            if decision.event.state == TrackerState::Ambiguous && resolved {
                decision = self.decide(&scored, &fitting, true, &ctx);
            }
            if decision.event.state == TrackerState::Ambiguous {
                let take = if retained == 0 { 1 } else { retained };
                decision.event.hypotheses = Some(fitting.iter().take(take).map(|&i| self.to_candidate(&scored[i].m, 0.0)).collect());
            }
            if decision.event.state == TrackerState::Locked {
                if let Some(h) = &mut self.hyps {
                    h.reset();
                }
            }
        }
        // First lock only. A suffix window can prefer a look-alike whose own ayah matches the tail. Score each
        // candidate on the contiguous ayahs back to the speech onset, and drop the commit when that winner is beaten
        // by the same margin that would commit a lock. A winner that is not beaten is left exactly as ranked.
        // An opening that already starts on an ayah's first word is the clean case: the heard onset is that ayah, and
        // the candidate stays. The veto is for a tail match, whose own preceding ayah has to cover the onset.
        let locked = decision.event.state == TrackerState::Locked;
        let ayah_start = locked && index.words[self.first_word(&scored[fitting[0]].m)].word == 1;
        if locked && !self.ever_locked && fitting.len() > 1 && !ayah_start {
            let speech = self.onset_speech();
            if speech.0.len() >= self.min_phonemes {
                let costs: Vec<f64> = fitting.iter().map(|&i| self.contiguous_run_cost(&scored[i].m, &speech.0, &speech.1)).collect();
                let best = costs.iter().fold(f64::INFINITY, |a, &b| js::min(a, b));
                if costs[0] - best >= required {
                    let kept: Vec<usize> = fitting.iter().enumerate().filter(|&(k, _)| costs[k] - best < required).map(|(_, &i)| i).collect();
                    if !kept.is_empty() {
                        decision = self.decide(&scored, &kept, false, &ctx);
                    }
                }
            }
        }
        self.posteriors = frames;
        Assessment { event: decision.event, lock: decision.lock, top: decision.top, trace: TraceFn::Assess(Box::new(decision.trace)) }
    }

    fn decide(&self, scored: &[Scored], pool: &[usize], resolved: bool, ctx: &AssessCtx) -> Decision {
        let (n, required) = (ctx.n, ctx.required);
        // How far each candidate leads the best other fitting candidate; negative when it trails.
        let lead = |c: usize| pool.iter().filter(|&&o| o != c).fold(f64::INFINITY, |acc, &o| js::min(acc, scored[o].score - scored[c].score));
        let top: Option<usize> = pool.first().copied();
        let separated = top.is_some_and(|t| resolved || lead(t) >= required);
        let terms = |c: usize| -> (f64, f64) {
            let m = &scored[c].m;
            let per_fit = js::max(0.0, 1.0 - m.per / self.max_per);
            let flank_support = !self.ever_locked && ctx.heard_boundaries.as_ref().is_some_and(|hb| self.has_acquisition_flanks(m, hb));
            (
                // The weighted cost cap still applies. Exact flanks keep one error from shrinking confidence twice.
                per_fit * (if flank_support { 1.0 } else { js::max(0.0, 1.0 - self.fit_cost(m) / self.max_cost) }),
                js::min(1.0, js::max(0.0, 0.5 + lead(c) / (2.0 * required))),
            )
        };
        let confidence = |c: usize| {
            let t = terms(c);
            t.0 * t.1
        };
        let enough = n >= self.min_phonemes
            && top.is_some_and(|t| {
                self.last_word(&scored[t].m) as i64 - self.first_word(&scored[t].m) as i64 + 1 >= self.min_words as i64 && confidence(t) >= self.min_lock_confidence
            });
        let state = if top.is_none() {
            TrackerState::Lost
        } else if !separated {
            TrackerState::Ambiguous
        } else if !enough {
            TrackerState::Acquiring
        } else {
            TrackerState::Locked
        };
        // Ambiguous lists every candidate within the margin of the best; otherwise only the best.
        let shown: Vec<usize> = match top {
            None => Vec::new(),
            Some(t) if separated => vec![t],
            Some(t) => pool.iter().copied().filter(|&c| scored[c].score - scored[t].score < required).collect(),
        };
        let candidates: Vec<PositionCandidate> = shown.iter().map(|&c| self.to_candidate(&scored[c].m, confidence(c))).collect();
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: self.index.version.clone(),
            expected: if state == TrackerState::Locked { Some(candidates[0].word) } else { None },
            observed: candidates,
            state,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        let trace = if self.options.trace {
            AssessTrace {
                scored: scored.iter().map(|c| c.m.clone()).collect(),
                to: state,
                top: top.map(|t| scored[t].m.clone()),
                lead_top: top.map_or(f64::NAN, lead),
                required,
                heard_boundaries: ctx.heard_boundaries.clone(),
            }
        } else {
            AssessTrace { scored: Vec::new(), to: state, top: None, lead_top: f64::NAN, required, heard_boundaries: None }
        };
        let lock = if state == TrackerState::Locked { top.map(|t| scored[t].m.clone()) } else { None };
        let top_m = match top {
            Some(t) if n >= self.min_phonemes && confidence(t) > 0.0 => Some(scored[t].m.clone()),
            _ => None,
        };
        Decision { event, lock, trace, top: top_m }
    }

    /// `trace(from)`: a trace as it reads the tracker's state now.
    fn build_trace(&self, f: &TraceFn, from: Option<TrackerState>) -> TrackerTrace {
        match f {
            TraceFn::Quiet { to, shortlist } => TrackerTrace {
                shortlist: shortlist.clone(),
                transition: TrackerTransition { from, to: *to },
                path: None,
                decision: None,
            },
            TraceFn::Assess(t) => {
                let shortlist = t
                    .scored
                    .iter()
                    .map(|m| TraceCandidate {
                        span: self.to_candidate(m, 0.0).span,
                        offset: m.offset,
                        length: m.length,
                        votes: m.votes,
                        cost: self.norm_cost(m),
                        per: m.per,
                    })
                    .collect();
                let decision = t.top.as_ref().map(|m| {
                    let per_fit = js::max(0.0, 1.0 - m.per / self.max_per);
                    let flank_support = !self.ever_locked && t.heard_boundaries.as_ref().is_some_and(|hb| self.has_acquisition_flanks(m, hb));
                    TraceDecision {
                        fit: per_fit * (if flank_support { 1.0 } else { js::max(0.0, 1.0 - self.fit_cost(m) / self.max_cost) }),
                        separation: js::min(1.0, js::max(0.0, 0.5 + t.lead_top / (2.0 * t.required))),
                        lead_edits: t.lead_top / UNIT,
                        required_edits: t.required / UNIT,
                    }
                });
                TrackerTrace {
                    shortlist,
                    transition: TrackerTransition { from, to: t.to },
                    path: t.scored.first().map(|m| m.path.clone()),
                    decision,
                }
            }
        }
    }

    fn marked(&self, event: PositionEvent) -> PositionEvent {
        if self.arm { PositionEvent { span_hold: Some(true), ..event } } else { event }
    }

    fn emit(&mut self, event: PositionEvent, trace: &TraceFn) -> PositionEvent {
        let from = self.last.as_ref().map(|l| l.state);
        let out = self.marked(event);
        if let Some(mut contest) = self.opening_contest.take() {
            page_lit(&self.index, &mut contest, &out);
            self.opening_contest = Some(contest);
        }
        self.last = Some(out.clone());
        if self.options.trace {
            let t = self.build_trace(trace, from);
            PositionEvent { trace: Some(t), ..out }
        } else {
            out
        }
    }

    fn unchanged(&self, event: &PositionEvent) -> bool {
        self.last.as_ref().is_some_and(|l| bare(l) == bare(event))
    }

    fn evaluate(&mut self, final_: bool) -> Vec<PositionEvent> {
        if self.observed.is_empty() {
            return Vec::new();
        }
        let a = self.assess_outside_phrases();
        if let Some(lock) = &a.lock {
            if !self.ever_locked && longest_span_at(&self.all_spans, self.last_word(lock)).is_some() {
                self.arm = true;
            }
        }
        if self.unchanged(&a.event) && !final_ {
            return Vec::new();
        }
        if let (Some(lock), false) = (&a.lock, final_) {
            self.locked_on = Some(lock.clone());
        }
        let out = self.emit(a.event, &a.trace);
        // refinements.noLostBeforeLock: a memorization session has not lost its place before it first found it. Only the
        // report changes: `last` keeps the assessment, so trimming and re-emission work as before.
        if self.no_lost_before_lock && !self.ever_locked && out.state == TrackerState::Lost && !final_ {
            let mut o = out;
            o.state = TrackerState::Acquiring;
            if let Some(t) = &mut o.trace {
                t.transition.to = TrackerState::Acquiring;
            }
            return vec![o];
        }
        vec![out]
    }

    fn observe(&mut self, ph: &DecodedPhoneme) {
        let p = self.token_of(ph).expect("validated token");
        self.breath = self.heard_end >= 0 && self.is_pause(self.heard_end, ph.start) && ph.conf < BREATH_CONFIDENCE;
        self.heard_end = ph.end;
        self.observed_frames.push((ph.start, ph.end));
        self.observed.push(p);
        self.observed_conf.push(ph.conf);
        if !self.ever_locked {
            self.raw.push(p);
            self.raw_conf.push(ph.conf);
        }
        self.last_frame = self.last_frame.max(ph.end + 1);
        if let Some(ex) = &mut self.excursion {
            ex.phones.push(p);
            if ex.phones.len() > 480 {
                let drop = ex.phones.len() - 480;
                ex.phones.drain(..drop);
                ex.trimmed = true;
            }
        }
    }

    /// Keep only the latest `n` observed phonemes.
    fn keep_last(&mut self, n: usize) {
        if self.observed.len() <= n {
            return;
        }
        let drop = self.observed.len() - n;
        self.observed.drain(..drop);
        self.observed_conf.drain(..drop);
        self.observed_frames.drain(..drop);
    }

    /// Record one phoneme for phrase detection, with the local search's state before it and its cost; returns how many
    /// of the latest phonemes form a whole phrase that ends here, and which.
    fn hear(&mut self, p: char, state: Option<LocalSaved>, cost: f64) -> Option<(String, usize)> {
        if self.phrase_list.is_empty() {
            return None;
        }
        self.heard.push(p);
        self.heard_cost.push(cost);
        self.heard_state.push(state);
        if self.heard.len() > HEARD {
            self.heard.remove(0);
            self.heard_cost.remove(0);
            self.heard_state.remove(0);
        }
        for phrase in &self.phrase_list {
            let n = phrase.p.len();
            let lo = (self.heard.len() as i64 - (n as f64 * 1.6).ceil() as i64 - 4).max(0) as usize;
            let a = align_substring(&self.heard, lo, self.heard.len(), &phrase.p, |_| true, &AlignOptions::default());
            let Some(a) = a else { continue };
            if a.end + 1 < self.heard.len() || a.cost / UNIT / n as f64 > PHRASE_MAX_COST {
                continue;
            }
            // The phrase must be finished: its last two phonemes heard, not just cheap to leave out.
            let heard_end = a.path.iter().filter(|o| matches!(o, AlignmentOp::Match { obs_at, .. } if (*obs_at as i64) >= n as i64 - 2)).count();
            if heard_end < 2 {
                continue;
            }
            return Some((phrase.name.clone(), self.heard.len() - a.start));
        }
        None
    }

    /// The latest phonemes are a phrase still being said: hold off locking, a prefix like "a'udhu billahi" is Quran text too.
    fn phrase_in_progress(&self) -> bool {
        for phrase in &self.phrase_list {
            let n = phrase.p.len() as i64;
            let mut k = (n - 2).min(self.heard.len() as i64);
            while k >= PHRASE_PREFIX {
                let tail = &self.heard[self.heard.len() - k as usize..];
                let a = align_substring(&phrase.p, 0, (n - 2) as usize, tail, |o| o == 0, &AlignOptions { conf: None, strict_start: true });
                if a.is_some_and(|a| a.cost / UNIT / k as f64 <= PHRASE_MAX_COST / 2.0) {
                    return true;
                }
                k -= 1;
            }
        }
        false
    }

    /// The window's latest phonemes restate its start: a restart still being said, not yet a repeat to collapse.
    fn repeat_in_progress(&self) -> bool {
        let mut k = MAX_REPEAT.min(self.observed.len() >> 1) as i64;
        while k >= RESTART_PREFIX {
            let tail = &self.observed[self.observed.len() - k as usize..];
            let a = align_substring(&self.observed, 0, self.observed.len() - k as usize, tail, |o| o == 0, &AlignOptions { conf: None, strict_start: true });
            if a.is_some_and(|a| a.cost / UNIT / k as f64 <= REPEAT_MAX_COST) {
                return true;
            }
            k -= 1;
        }
        false
    }

    /// Assess, but never lock while a phrase or a repeat is in progress, or right after a phrase ended before new speech.
    fn assess_outside_phrases(&mut self) -> Assessment {
        let a = self.assess();
        let phrase_just_ended = self.phrase_cut > 0 && (self.observed.len() as i64 - self.phrase_cut as i64) < self.min_phonemes as i64;
        if a.lock.is_none() || self.phrase_list.is_empty() || (!phrase_just_ended && !self.phrase_in_progress() && !self.repeat_in_progress()) {
            return a;
        }
        let event = PositionEvent { state: TrackerState::Acquiring, expected: None, ..a.event };
        let trace = match a.trace {
            TraceFn::Assess(mut t) => {
                t.to = TrackerState::Acquiring;
                TraceFn::Assess(t)
            }
            q => q,
        };
        Assessment { event, lock: None, top: None, trace }
    }

    /// An immediately repeated block at the end of the window ("Alif Lam Mim" twice) is a repetition, not two ayahs: keep
    /// one copy, so global search doesn't prefer passages that happen to continue like the repeat.
    fn collapse_repeat(&mut self) {
        let mut n = MAX_REPEAT.min(self.observed.len() >> 1) as i64;
        while n >= MIN_REPEAT {
            let nu = n as usize;
            let len = self.observed.len();
            let tail: Vec<char> = self.observed[len - nu..].to_vec();
            let before: Vec<char> = self.observed[len - 2 * nu..len - nu].to_vec();
            let a = align_substring(&before, 0, nu, &tail, |o| o == 0, &AlignOptions { conf: None, strict_start: true });
            if let Some(a) = a {
                if a.end as i64 >= n - 1 && a.cost / UNIT / n as f64 <= REPEAT_MAX_COST {
                    let at = len - 2 * nu;
                    let mut collapsed: Vec<char> = self.observed[..at].to_vec();
                    collapsed.extend_from_slice(&tail);
                    let mut conf: Vec<f64> = self.observed_conf[..at].to_vec();
                    conf.extend_from_slice(&self.observed_conf[len - nu..]);
                    // Quran text can itself contain a near-repeat (من أجر إن أجري). Removing it would manufacture evidence
                    // for a different passage. Keep the whole phrase whenever it fits the reference at least as well.
                    let cost = |text: &[char], confidence: &[f64]| self.fuzzy_matches(text, confidence).iter().fold(f64::INFINITY, |acc, m| js::min(acc, m.cost));
                    if cost(&self.observed, &self.observed_conf) <= cost(&collapsed, &conf) {
                        n -= 1;
                        continue;
                    }
                    self.observed = collapsed;
                    self.observed_conf = conf;
                    self.observed_frames.drain(at..at + nu);
                    return;
                }
            }
            n -= 1;
        }
    }

    fn forget(&mut self) {
        self.heard.clear();
        self.heard_cost.clear();
        self.heard_state.clear();
    }

    /// Drop the latest `n` observed phonemes.
    fn drop_last(&mut self, n: usize) {
        let keep = self.observed.len().saturating_sub(n);
        self.observed.truncate(keep);
        self.observed_conf.truncate(keep);
        self.observed_frames.truncate(keep);
    }

    /// An observed phoneme's frames and decoder confidence (`heardAt`), by its index in the aligned string.
    fn heard_frame(&self, h: HeardAt, j: i64) -> Option<Frame> {
        match h {
            HeardAt::Observed => {
                if j < 0 {
                    return None;
                }
                let j = j as usize;
                self.observed_frames.get(j).map(|&(start, end)| Frame { start, end, conf: self.observed_conf[j] })
            }
            HeardAt::Frames { frames, base } => {
                let k = base as i64 + j;
                if k < 0 { None } else { frames.get(k as usize).copied() }
            }
        }
    }

    /// How a lock's match entered its last word: on a risky step (its first phoneme there deleted or not heard as
    /// written, or one that may be a breath: heard after a pause, below `BREATH_CONFIDENCE`; `heard_at` gives an observed
    /// phoneme's frames and confidence), and how many of that word's phonemes it heard as written.
    fn lock_entry(&self, m: &Match, heard_at: HeardAt) -> LockEntry {
        let index = &self.index;
        let w = &index.words[self.last_word(m)];
        let in_word: Vec<(usize, &AlignmentOp)> = m
            .path
            .iter()
            .enumerate()
            .filter(|(_, o)| !is_ins(o) && m.offset + op_ref_at(o).unwrap() >= w.start && m.offset + op_ref_at(o).unwrap() < w.end)
            .collect();
        let first = in_word.first().copied();
        let mut risky = first.is_none_or(|(_, o)| !is_match(o));
        if let Some((_, AlignmentOp::Match { obs_at, .. })) = first {
            let (at, before) = (self.heard_frame(heard_at, *obs_at as i64), self.heard_frame(heard_at, *obs_at as i64 - 1));
            risky = match (at, before) {
                (Some(at), Some(before)) => self.is_pause(before.end, at.start) && at.conf < BREATH_CONFIDENCE,
                _ => false,
            };
        }
        let once = |ref_at: usize, r: char| m.offset + ref_at == w.start || index.phonemes[m.offset + ref_at - 1] != r;
        let consonants = in_word
            .iter()
            .filter(|(_, o)| matches!(o, AlignmentOp::Match { ref_, ref_at, .. } if is_consonant(*ref_) && once(*ref_at, *ref_)))
            .count();
        // refinements.consonantConfirm: the path's last `CONFIRM` heard phonemes up to the word's first, as the local
        // search's step costs read them: not all heard as written.
        let mut weak = first.is_none();
        if let Some((first_at, _)) = first {
            let mut heard = 0;
            let mut k = first_at as i64;
            while k >= 0 && heard < CONFIRM {
                let o = &m.path[k as usize];
                if !is_del(o) {
                    heard += 1;
                }
                if !is_match(o) {
                    weak = true;
                }
                k -= 1;
            }
        }
        LockEntry { matches: in_word.iter().filter(|(_, o)| is_match(o)).count(), consonants, weak: weak || risky }
    }

    /// refinements.consonantConfirm, refinements.rivalHold: phonemes `heard` in word `wi` fit the opening of a word a
    /// skip forward from it lands on (a later word of its ayah, or the next ayah's first word; with `passageWindow`, none
    /// past the declared passage's end while the search is inside it) at no more cost than they fit the word itself:
    /// the reciter may have left the word out and be saying that one. With `misheard`, only when the word itself does
    /// not fit them as written: phonemes heard as written are the word's, the run's order decides, and the word shows at
    /// once. It reads only what was heard in the word, so a lock and the run that follows it judge a word alike,
    /// wherever the pushes fall.
    fn fits_elsewhere(&self, wi: usize, heard: &[char], misheard: bool) -> bool {
        if heard.is_empty() {
            return false;
        }
        let index = &self.index;
        let fit = |start: usize| -> Option<f64> {
            let mut f = growing_fit(Arc::clone(&index.phonemes), start, index.phonemes.len().min(start + 2 * heard.len() + 2));
            for &p in heard {
                f.push(p);
            }
            f.cost()
        };
        let own = fit(index.words[wi].start);
        let Some(own) = own else { return false };
        if misheard && own == 0.0 {
            return false;
        }
        let end = self.ayah_end_of(wi);
        let mut last: i64 = if end < index.words.len() && index.words[end].surah == index.words[wi].surah { self.spoken(end) as i64 } else { -1 };
        if last < 0 {
            last = end as i64 - 1;
        }
        if self.bounded_at(index.words[wi].start) {
            last = last.min(self.bounds.as_ref().unwrap().to as i64);
        }
        let mut k = wi as i64 + 1;
        while k <= last {
            let Some(w) = index.words.get(k as usize) else { break };
            if w.end > w.start {
                let cost = fit(w.start);
                if cost.is_some_and(|c| c <= own) {
                    return true;
                }
            }
            k += 1;
        }
        false
    }

    /// refinements.passageWindow: the local search at `offset` is inside the declared passage (`LocalSearchOptions.passage`).
    fn bounded_at(&self, offset: usize) -> bool {
        self.bounds.as_ref().is_some_and(|b| offset >= b.ph_from && offset <= b.ph_to)
    }

    /// The phonemes a lock on `m` heard in word `wi`, from the first one its path placed there.
    fn heard_in(&self, m: &Match, wi: usize) -> Vec<char> {
        let w = &self.index.words[wi];
        let mut heard: Vec<char> = Vec::new();
        for op in &m.path {
            let skip = match op {
                AlignmentOp::Del { .. } => true,
                AlignmentOp::Ins { .. } => heard.is_empty(),
                AlignmentOp::Match { ref_at, .. } | AlignmentOp::Sub { ref_at, .. } => m.offset + ref_at < w.start,
            };
            if skip {
                continue;
            }
            match op {
                AlignmentOp::Match { ref_, .. } => heard.push(*ref_),
                AlignmentOp::Sub { obs, .. } | AlignmentOp::Ins { obs, .. } => heard.push(*obs),
                AlignmentOp::Del { .. } => {}
            }
        }
        heard
    }

    /// The word a lock on `m` shows, on the terms the local search shows a word by once it takes over: unless it opens an
    /// ayah, a later word the lock is still inside, while another word's opening fits what was heard of it as well
    /// (`fits_elsewhere`), shows only once two of its consonants were heard as written if it was entered on weak evidence
    /// (`consonantConfirm`), and four of its phonemes if what was heard of it is not all as written (`rivalHold`).
    fn lock_word(&self, m: &Match, heard_at: HeardAt) -> usize {
        let last = self.last_word(m);
        let before = self.spoken_step(last as i64, -1);
        if (self.consonant_confirm || self.rival_hold)
            && before >= self.first_word(m) as i64
            && !self.opens_ayah(last)
            && m.offset + m.length < self.index.words[last].end
        {
            let entry = self.lock_entry(m, heard_at);
            let length = self.index.words[last].end - self.index.words[last].start;
            let heard = self.heard_in(m, last);
            if self.consonant_confirm
                && entry.weak
                && entry.consonants < CONFIRM_CONSONANTS.min(self.consonants_of(last))
                && self.fits_elsewhere(last, &heard, false)
            {
                return before as usize;
            }
            if self.rival_hold && entry.matches < RIVAL_MATCHES.min(length) && self.fits_elsewhere(last, &heard, true) {
                return before as usize;
            }
        }
        last
    }

    fn start_local(&mut self, m: &Match, heard_at: HeardAt) {
        // refinements.declaredStart: a new lock (a relocation, a reacquisition) ends the take's opening contest, and the
        // second look a move waits for (refinements.declaredMove).
        self.opening_contest = None;
        self.rejudge = None;
        // The run goes on counting the matches the lock heard in its last word, from how it entered it
        // (a relocation to a twin passage starts after a whole word, heard).
        let entry = if (self.consonant_confirm || self.rival_hold) && m.length > 0 {
            self.lock_entry(m, heard_at)
        } else {
            LockEntry { matches: 0, consonants: 0, weak: false }
        };
        self.run_word = if m.length > 0 { self.last_word(m) as i64 } else { self.index.word_at(m.offset.saturating_sub(1)) as i64 };
        self.weak_entry = self.consonant_confirm && entry.weak;
        let heard = if (self.consonant_confirm || self.rival_hold) && m.length > 0 { self.heard_in(m, self.run_word as usize) } else { Vec::new() };
        self.word_heard = (self.run_word, heard);
        self.local = Some(create_local_search_with(
            Arc::clone(&self.index),
            Arc::clone(&self.local_tables),
            LocalStart {
                offset: m.offset + m.length,
                origin: m.offset,
                edits: js::math_round(m.per * m.length as f64) as usize,
                word_matches: Some(entry.matches),
                consonant_matches: Some(entry.consonants),
            },
            LocalSearchOptions {
                count_matches: Some(self.consonant_confirm || self.rival_hold),
                count_consonants: Some(self.consonant_confirm || self.rival_hold),
                restart_no_entry: Some(self.restart_no_entry),
                passage: self.bounds.as_ref().map(|b| LocalPassage { from: b.ph_from, to: b.ph_to }),
            },
        ));
        self.weak = false;
        self.pending = None;
        self.reacquiring = false;
        self.holding = None;
        if self.ever_locked {
            self.arm = false;
        }
        self.ever_locked = true;
        self.raw.clear();
        self.raw_conf.clear();
        self.phrase_leads.borrow_mut().clear();
        self.onset_cut = 0;
        self.surah_start = false;
        self.basmala_heard = false;
        self.fatiha_next = false;
        self.takbir_heard = false;
        self.after_basmala = None;
        self.after_phrase = false;
        self.twin = None;
        self.keep_last(0);
    }

    /// Memorization holds the expected bookmark where a jump left it; free mode follows the reciter.
    fn expected_for(&self, word: WordRef) -> WordRef {
        self.frozen.unwrap_or(word)
    }

    /// Neither a jump nor a passage change happened, so the bookmark stays where local tracking last trusted it.
    fn expected_while_lost(&self) -> Option<WordRef> {
        self.frozen.or(self.steady)
    }

    fn near(&self, m: &Match, offset: usize) -> bool {
        // refinements.passageWindow: the local search, inside the passage, does not jump past its end.
        if self.bounded_at(offset) && self.last_word(m) > self.bounds.as_ref().unwrap().to {
            return false;
        }
        let a = &self.index.words[self.last_word(m)];
        let b = &self.index.words[self.index.word_at(offset.saturating_sub(1))];
        a.surah == b.surah && (i64::from(a.ayah) - i64::from(b.ayah)).abs() <= NEAR_AYAHS
    }

    /// Same passage the local search would keep: not a relocation.
    fn near_word(a: &WordRef, b: &WordRef) -> bool {
        a.surah == b.surah && (i64::from(a.ayah) - i64::from(b.ayah)).abs() <= NEAR_AYAHS
    }

    fn spoken_step(&self, wi: i64, dir: i64) -> i64 {
        spoken_step_in(&self.index, wi, dir)
    }

    /// Heard words of a destination match: reference word, and the phonemes the alignment heard for it.
    fn destination_words(&self, m: &Match) -> Vec<DestinationWord> {
        let index = &self.index;
        let mut groups: Vec<(i64, Vec<char>)> = Vec::new();
        let mut cur: Option<usize> = None;
        let mut lead: Vec<char> = Vec::new();
        for op in &m.path {
            if let AlignmentOp::Ins { obs, .. } = op {
                match cur {
                    Some(c) => groups[c].1.push(*obs),
                    None => lead.push(*obs),
                }
                continue;
            }
            let ref_at = op_ref_at(op).unwrap();
            let wi = index.word_at((m.offset + ref_at).min(index.phonemes.len() - 1)) as i64;
            if cur.is_none_or(|c| groups[c].0 != wi) {
                groups.push((wi, std::mem::take(&mut lead)));
                cur = Some(groups.len() - 1);
            }
            let c = cur.unwrap();
            match op {
                AlignmentOp::Match { ref_, .. } => groups[c].1.push(*ref_),
                AlignmentOp::Sub { obs, .. } => groups[c].1.push(*obs),
                _ => {}
            }
        }
        if !lead.is_empty() {
            if let Some(g) = groups.first_mut() {
                let mut l = lead;
                l.extend_from_slice(&g.1);
                g.1 = l;
            } else {
                groups.push((-1, lead));
            }
        }
        groups
            .into_iter()
            .filter(|g| !g.1.is_empty() && g.0 >= 0)
            .map(|g| {
                let w = &index.words[g.0 as usize];
                DestinationWord { destination: index.phonemes[w.start..w.end].to_vec(), heard: g.1 }
            })
            .collect()
    }

    fn anchor_words_from(&self, wi: usize, n: usize) -> Vec<Vec<char>> {
        let index = &self.index;
        let mut out: Vec<Vec<char>> = Vec::new();
        let mut k = wi;
        while k < index.words.len() && out.len() < n {
            let w = &index.words[k];
            if w.end > w.start {
                out.push(index.phonemes[w.start..w.end].to_vec());
            }
            k += 1;
        }
        out
    }

    /// A distant lock relocates only when enough heard words fit it better than the anchor plus one inserted word.
    /// The anchor start is whichever of the cursor and its neighbours that hypothesis explains cheapest: the cursor
    /// sits on the word before a shared word as often as on the shared word itself.
    fn relocation_commits(&self, m: &Match, anchor_wi: usize) -> bool {
        let heard = self.destination_words(m);
        if heard.len() < self.min_words {
            return false;
        }
        let a = anchor_wi as i64;
        let next = self.spoken_step(a, 1);
        let seeds: Vec<i64> = [a, self.spoken_step(a, -1), next, self.spoken_step(next, 1)].into_iter().filter(|&i| i >= 0).collect();
        let mut best: Option<RelocationSupport> = None;
        for seed in seeds {
            let fit = relocation_support(&self.anchor_words_from(seed as usize, heard.len() + 1), &heard, self.min_separation, self.separation_scale);
            if let Some(fit) = fit {
                if best.is_none_or(|b| fit.total < b.total) {
                    best = Some(fit);
                }
            }
        }
        best.is_some_and(|b| b.count >= self.min_words)
    }

    /// The anchor stays locked and relocation search continues. One event tells the checker to downgrade issues open
    /// now; `last` stays the plain lock, so later re-emits of the anchor compare unchanged.
    fn begin_hold(&mut self) -> PositionEvent {
        if let Some(twin) = self.twin.take() {
            self.twin_settled.insert(span_id(&twin.span));
        }
        if self.memorization && self.frozen.is_none() {
            self.frozen = self.steady;
        }
        let anchor = settled(self.last.as_ref().expect("a lock was reported"));
        self.holding = Some(anchor.clone());
        self.local = None;
        self.weak = false;
        self.pending = None;
        self.reacquiring = true;
        let anchor_state = anchor.state;
        let event = PositionEvent { time_ms: self.now_ms(), hold: Some(Hold::Start), ..anchor };
        if self.options.trace {
            let t = self.build_trace(&TraceFn::quiet(TrackerState::Locked), Some(anchor_state));
            PositionEvent { trace: Some(t), ..event }
        } else {
            event
        }
    }

    fn lost_event(&mut self, time_ms: f64, trace: &TraceFn) -> PositionEvent {
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms,
            reference_version: self.index.version.clone(),
            expected: self.expected_while_lost(),
            observed: Vec::new(),
            state: TrackerState::Lost,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        self.emit(event, trace)
    }

    /// Next word that has its own phonemes. Assimilated words are skipped.
    fn spoken(&self, wi: usize) -> usize {
        let mut k = wi;
        while k < self.index.words.len() && self.index.words[k].end == self.index.words[k].start {
            k += 1;
        }
        k
    }

    fn ayah_start_of(&self, wi: usize) -> usize {
        let words = &self.index.words;
        let mut k = wi;
        let w = &words[wi];
        while k > 0 && words[k - 1].surah == w.surah && words[k - 1].ayah == w.ayah {
            k -= 1;
        }
        k
    }

    fn ayah_end_of(&self, wi: usize) -> usize {
        let words = &self.index.words;
        let mut k = wi + 1;
        let w = &words[wi];
        while k < words.len() && words[k].surah == w.surah && words[k].ayah == w.ayah {
            k += 1;
        }
        k
    }

    fn phones_between(&self, from: i64, to: i64) -> Vec<char> {
        let index = &self.index;
        if from < 0 || to <= from || to as usize > index.words.len() {
            return Vec::new();
        }
        index.phonemes[index.words[from as usize].start..index.words[to as usize - 1].end].to_vec()
    }

    fn skeleton(&self, from: usize, to: usize) -> String {
        let mut s = String::new();
        for i in from..to {
            s.push_str(&letter_skeleton(self.index.word_text.get(i).map_or("", |t| t.as_str())));
            s.push('\0');
        }
        s
    }

    /// A jump off the in-order ayah onto a parallel copy. Closed when a later lock is that copy's in-order
    /// continuation and the skipped-over text fits the excursion's phones no worse than the copy does.
    /// Exact copies tie. A one-word variant pays that word's edits, so the heard copy is the cheaper one.
    fn begin_excursion(&mut self, from_wi: i64, m: &Match) {
        let dest_wi = self.first_word(m);
        if from_wi < 0 {
            return;
        }
        if let Some(ex) = &self.excursion {
            if dest_wi >= ex.dest && dest_wi < ex.dest + ex.length {
                return;
            }
        }
        let at = self.last_word(m) as i64;
        if let Some(span) = longest_span_at(&self.all_spans, dest_wi) {
            let dest = span.starts.iter().copied().find(|&st| dest_wi >= st && dest_wi < st + span.length);
            let home = span.starts.iter().copied().find(|&st| from_wi >= st as i64 && from_wi < (st + span.length) as i64);
            if let (Some(dest), Some(home)) = (dest, home) {
                if dest != home {
                    let entry = (span.length as i64 - 1).min(at - dest as i64).max(0) as usize;
                    self.excursion = Some(Excursion { home, dest, length: span.length, entry, phones: Vec::new(), trimmed: false });
                    return;
                }
            }
        }
        let n_words = self.index.words.len();
        let home_lo: i64 = if (from_wi as usize) < n_words { self.ayah_end_of(from_wi as usize) as i64 } else { -1 };
        let dest_lo: i64 = if dest_wi < n_words { self.ayah_start_of(dest_wi) as i64 } else { -1 };
        if home_lo >= 0 && (home_lo as usize) < n_words && dest_lo >= 0 && dest_lo != home_lo {
            let (home_lo, dest_lo) = (home_lo as usize, dest_lo as usize);
            let home_hi = self.ayah_end_of(home_lo);
            let dest_hi = self.ayah_end_of(dest_lo);
            let length = home_hi - home_lo;
            if length > 0 && dest_hi - dest_lo == length && self.skeleton(home_lo, home_hi) == self.skeleton(dest_lo, dest_hi) {
                let entry = (length as i64 - 1).min(at - dest_lo as i64).max(0) as usize;
                self.excursion = Some(Excursion { home: home_lo, dest: dest_lo, length, entry, phones: Vec::new(), trimmed: false });
                return;
            }
        }
        self.excursion = None;
    }

    /// Retro locked event, or `None` when this lock does not close the excursion.
    fn finish_excursion(&mut self, dest_wi: i64) -> Option<PositionEvent> {
        let ex = self.excursion.as_ref()?;
        if ex.trimmed || dest_wi < 0 {
            return None;
        }
        if dest_wi >= ex.dest as i64 && dest_wi < (ex.dest + ex.length) as i64 {
            return None;
        }
        let cont = self.spoken(ex.home + ex.length) as i64;
        // Landing here is the commit: the search already preferred this continuation by the commit margin.
        if dest_wi < cont || dest_wi >= cont + 4 {
            return None;
        }
        let from = ex.entry;
        let home_text = self.phones_between((ex.home + from) as i64, (ex.home + ex.length) as i64);
        let dest_text = self.phones_between((ex.dest + from) as i64, (ex.dest + ex.length) as i64);
        let home_cost = anchor_fit_cost(&home_text, &ex.phones);
        let dest_cost = anchor_fit_cost(&dest_text, &ex.phones);
        // Exact copies tie. A one-word variant pays that word, so the copy that was heard stays cheaper.
        let (Some(home_cost), Some(dest_cost)) = (home_cost, dest_cost) else { return None };
        if home_cost > dest_cost {
            return None;
        }
        let (home, dest, length) = (ex.home, ex.dest, ex.length);
        let end = home + length - 1;
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: self.index.version.clone(),
            expected: Some(self.expected_for(self.ref_(home))),
            observed: vec![PositionCandidate {
                word: self.ref_(end),
                span: WordSpan { start: self.ref_(home), end: self.ref_(end) },
                confidence: 1.0,
                cost: 0.0,
                per: 0.0,
                prefix: None,
            }],
            state: TrackerState::Locked,
            hold: None,
            relocated: Some(Relocated { from: self.ref_(dest), to: self.ref_(home) }),
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        Some(self.emit(event, &TraceFn::quiet(TrackerState::Locked)))
    }

    fn take_jump(&mut self, from_wi: i64, m: &Match) -> Option<PositionEvent> {
        let closing = self.finish_excursion(self.first_word(m) as i64);
        if closing.is_some() {
            self.excursion = None;
            return closing;
        }
        self.begin_excursion(from_wi, m);
        None
    }

    /// While the lock sits in a slot-differing span, score heard phones against each member's next word. The current
    /// copy wins when its own continuation fits. Another copy wins only when the heard word fits that continuation and
    /// beats every other member by the commit margin. Held slot accusations then follow that copy.
    fn consider_twin(&mut self, p: char, pos: &LocalPosition) -> Option<PositionEvent> {
        let index = Arc::clone(&self.index);
        let wi = index.word_at(pos.offset.saturating_sub(1));
        let outside = longest_span_at(&self.all_spans, wi).is_none();
        if self.twin.is_none() && !self.arm {
            return None;
        }
        if self.twin.is_none() {
            if outside {
                self.arm = false;
                return None;
            }
            let span = longest_span_at(&self.all_spans, wi)?.clone();
            if self.twin_settled.contains(&span_id(&span)) {
                return None;
            }
            let member_start = span.starts.iter().copied().find(|&st| wi >= st && wi < st + span.length)?;
            let end_wi = member_start + span.length;
            if end_wi >= index.words.len() {
                return None;
            }
            self.twin = Some(Twin { span, member_start, end_phone: index.words[end_wi].start, buf: Vec::new() });
        }
        let (member_start, span) = {
            let twin = self.twin.as_mut().unwrap();
            // A clean phone still inside the span belongs to the shared text, not to the continuation.
            if pos.offset <= twin.end_phone && pos.step_cost < 1.0 {
                twin.buf.clear();
            } else {
                twin.buf.push(p);
                if twin.buf.len() > 96 {
                    let drop = twin.buf.len() - 96;
                    twin.buf.drain(..drop);
                }
            }
            (twin.member_start, twin.span.clone())
        };
        let candidates: Vec<ContinuationCandidate> = span
            .starts
            .iter()
            .map(|&st| {
                let w = self.spoken(st + span.length);
                let phonemes = index.words.get(w).map_or(Vec::new(), |word| index.phonemes[word.start..word.end].to_vec());
                ContinuationCandidate { id: st as i64, phonemes }
            })
            .collect();
        let (min_separation, separation_scale) = (self.min_separation, self.separation_scale);
        let buf = self.twin.as_ref().unwrap().buf.clone();
        let pick = continuation_decision(&buf, &candidates, member_start as i64, &|n| commit_margin(n, min_separation, separation_scale), self.max_cost);
        // The continuation settled the copy. A later global return must not rebind it again.
        if pick.is_some() {
            self.excursion = None;
        }
        // Past the first continuation word with no unique other copy: keep the locked one and let the window move on.
        // The continuation word itself sits outside the span; the open span still gets to judge it.
        let Some(pick) = pick else {
            if wi < member_start + span.length + 4 {
                return None;
            }
            let from_wi = member_start;
            self.twin_settled.insert(span_id(&span));
            self.twin = None;
            if outside {
                self.arm = false;
            }
            let word = self.ref_(wi);
            self.emitted_since_lock = true;
            let event = PositionEvent {
                v: EVENT_SCHEMA_VERSION,
                time_ms: self.now_ms(),
                reference_version: index.version.clone(),
                expected: Some(self.expected_for(word)),
                observed: vec![PositionCandidate {
                    word,
                    span: WordSpan { start: self.ref_(index.word_at(pos.origin)), end: word },
                    confidence: 1.0,
                    cost: pos.recent_cost,
                    per: 0.0,
                    prefix: None,
                }],
                state: TrackerState::Locked,
                hold: None,
                relocated: Some(Relocated { from: self.ref_(from_wi), to: self.ref_(from_wi) }),
                span_hold: None,
                withdrawn: None,
                trace: None,
                hypotheses: None,
            };
            return Some(self.emit(event, &TraceFn::quiet(TrackerState::Locked)));
        };
        let from_wi = member_start;
        let to_wi = pick.id as usize;
        self.twin_settled.insert(span_id(&span));
        self.twin = None;
        if outside {
            self.arm = false;
        }
        let at = if to_wi == from_wi { wi } else { self.spoken(to_wi + span.length) };
        let origin = if to_wi == from_wi { index.word_at(pos.origin) } else { to_wi };
        let word = self.ref_(at);
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: index.version.clone(),
            expected: Some(self.expected_for(word)),
            observed: vec![PositionCandidate {
                word,
                span: WordSpan { start: self.ref_(origin), end: word },
                confidence: 1.0,
                cost: pos.recent_cost,
                per: 0.0,
                prefix: None,
            }],
            state: TrackerState::Locked,
            hold: None,
            relocated: Some(Relocated { from: self.ref_(from_wi), to: self.ref_(to_wi) }),
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        self.emitted_since_lock = true;
        if to_wi != from_wi {
            let dest = index.words.get(at)?;
            self.step_costs.clear();
            self.start_local(&Match::plain(dest.end, 0, 0.0, 0.0, 0.0, Vec::new()), HeardAt::Observed);
        }
        Some(self.emit(event, &TraceFn::quiet(TrackerState::Locked)))
    }

    /// Word `wi` is its ayah's first spoken word.
    fn opens_ayah(&self, wi: usize) -> bool {
        self.spoken(self.ayah_start_of(wi)) == wi
    }

    /// refinements.consonantConfirm: the consonants of word `wi`, a doubled one once (as the local search counts them).
    fn consonants_of(&self, wi: usize) -> usize {
        let index = &self.index;
        let w = &index.words[wi];
        let mut n = 0;
        for k in w.start..w.end {
            if is_consonant(index.phonemes[k]) && (k == w.start || index.phonemes[k - 1] != index.phonemes[k]) {
                n += 1;
            }
        }
        n
    }

    /// refinements.consonantConfirm: the run's word `wi`, entered on weak evidence, has fewer than `CONFIRM_CONSONANTS`
    /// of its consonants heard as written, and what was heard of it fits another word's opening as well
    /// (`fits_elsewhere`).
    fn unconfirmed(&self, wi: usize, pos: &LocalPosition) -> bool {
        self.consonant_confirm
            && self.weak_entry
            && pos.consonant_matches < CONFIRM_CONSONANTS.min(self.consonants_of(wi))
            && self.word_heard.0 == wi as i64
            && self.fits_elsewhere(wi, &self.word_heard.1, false)
    }

    /// refinements.rivalHold: what was heard in word `wi`, not all as written, fits another word's opening in the window
    /// as well (`fits_elsewhere`), and fewer than `RIVAL_MATCHES` of its phonemes (all of a shorter word's) were heard as
    /// written.
    fn contested(&self, wi: usize, pos: &LocalPosition) -> bool {
        let w = &self.index.words[wi];
        self.rival_hold
            && pos.word_matches < RIVAL_MATCHES.min(w.end - w.start)
            && self.word_heard.0 == wi as i64
            && self.fits_elsewhere(wi, &self.word_heard.1, true)
    }

    /// The local search's position as an event, or `None` when its word and run start haven't changed.
    fn local_event(&mut self, shortlist: Vec<TraceCandidate>) -> Option<PositionEvent> {
        let index = Arc::clone(&self.index);
        let pos = self.local.as_ref().unwrap().position();
        let at = index.word_at(pos.offset - 1);
        // refinements.declaredStart: while the take's speech may still be another ayah's opening, the declared opening's
        // words show only as far as every rival in play shares them.
        let shown = match &self.opening_contest {
            Some(c) => (at as i64).min(c.shows) as usize,
            None => at,
        };
        let word = self.ref_(shown);
        let length = pos.offset - pos.origin;
        let per = if length > 0 { pos.edits as f64 / length as f64 } else { 0.0 };
        let confidence = js::max(0.0, 1.0 - per / self.max_per) * js::max(0.0, 1.0 - pos.recent_cost / self.max_cost);
        let candidate = PositionCandidate {
            word,
            span: WordSpan { start: self.ref_(index.word_at(pos.origin)), end: word },
            confidence,
            cost: pos.recent_cost,
            per,
            prefix: None,
        };
        let last = self.last.as_ref().expect("a lock was reported");
        let prev = last.observed.first()?.clone();
        if last.state == TrackerState::Locked && prev.word == word && prev.span.start == candidate.span.start {
            return None;
        }
        let new_run = prev.span.start != candidate.span.start;
        // A weak local search jumps around chasing evidence that may belong elsewhere; only its current run may advance. So
        // too while near rivals hold the take's opening contest open (refinements.declaredMove): the speech is one of theirs.
        if (self.weak || self.opening_contest.as_ref().is_some_and(|c| c.held)) && new_run {
            return None;
        }
        // A skip or restart shows once its landing fits: at a jump's onset, local skips chase audio that belongs elsewhere.
        if new_run && self.step_costs.len() >= CONFIRM {
            let tail = &self.step_costs[self.step_costs.len() - CONFIRM..];
            if tail.iter().fold(0.0, |a, b| a + b) / CONFIRM as f64 > CONFIRM_COST {
                return None;
            }
        }
        let last_state = last.state;
        if at as i64 != self.run_word {
            self.run_word = at as i64;
            // refinements.consonantConfirm: one of the run's last `CONFIRM` phonemes, this word's first among them, was not
            // heard as written (or may be a breath).
            self.weak_entry = self.consonant_confirm && (self.breath || pos.step_cost > 0.0 || self.step_costs.iter().any(|&c| c > 0.0));
        }
        let later = !new_run && last_state == TrackerState::Locked && shown == at && ref_order(&word, &prev.word) == Ordering::Greater;
        let mut observed = candidate;
        // refinements.consonantConfirm, refinements.rivalHold: a later word of the run that is not an ayah's first word
        // waits for its own evidence while the search is still inside it. Meanwhile the word before it, if the run has gone
        // past it without showing it and heard it as a visit counts a word read (`ADVANCE_MATCHES`), shows on its own: no
        // word that was heard is kept dark, and none shows with the next one. A word the path left out whole stays dark.
        if later && !self.opens_ayah(at) && pos.offset < index.words[at].end && (self.unconfirmed(at, &pos) || self.contested(at, &pos)) {
            let before = self.spoken_step(at as i64, -1);
            if before < 0 || ref_order(&self.ref_(before as usize), &prev.word) != Ordering::Greater {
                return None;
            }
            let bw = &index.words[before as usize];
            if pos.previous_matches < ADVANCE_MATCHES.min(bw.end - bw.start) {
                return None;
            }
            let b = self.ref_(before as usize);
            observed = PositionCandidate { word: b, span: WordSpan { end: b, ..observed.span }, ..observed };
        }
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: index.version.clone(),
            expected: Some(self.expected_for(observed.word)),
            observed: vec![observed],
            state: TrackerState::Locked,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        self.emitted_since_lock = true;
        Some(self.emit(event, &TraceFn::Quiet { to: TrackerState::Locked, shortlist }))
    }

    /// Global search over the latest phonemes, until it locks somewhere. While `holding`, the anchor stays locked:
    /// non-locked assessments are not emitted. A lock off the anchor emits `lost` and then the new place; a lock on
    /// the same passage emits only that lock, so tokens heard in the gap stay in the checker's window.
    fn reacquire(&mut self) -> Vec<PositionEvent> {
        let index = Arc::clone(&self.index);
        self.keep_last(WINDOW);
        if !self.phrase_list.is_empty() {
            self.collapse_repeat();
        }
        let mut a = self.assess_outside_phrases();
        // After a basmala ends a surah, the next surah is the expected continuation: its opening on top is enough.
        // Al-Fatiha excepted: in prayer any surah follows it.
        if a.lock.is_none() && a.top.is_some() {
            if let Some((from, _)) = self.after_basmala {
                if from.surah != 1 {
                    let top = a.top.clone().unwrap();
                    let first = &index.words[self.first_word(&top)];
                    if first.surah == from.surah + 1 && first.ayah == 1 {
                        let confidence = a.event.observed.first().map_or(0.0, |c| c.confidence);
                        let c = self.to_candidate(&top, confidence);
                        a.lock = Some(top);
                        a.event = PositionEvent { state: TrackerState::Locked, expected: Some(c.word), observed: vec![c], ..a.event };
                    }
                }
            }
        }
        if let Some(lock) = a.lock.clone() {
            let anchor_word = self.holding.as_ref().and_then(|h| h.observed.first()).map(|c| c.word);
            let dest = a.event.observed.first().map(|c| c.word);
            let release = match (&self.holding, anchor_word, dest) {
                (Some(_), Some(aw), Some(d)) => !Self::near_word(&aw, &d),
                _ => false,
            };
            let anchor_wi: i64 = match anchor_word {
                Some(aw) => index.words.iter().position(|w| w.surah == aw.surah && w.ayah == aw.ayah && w.word == aw.word).map_or(-1, |i| i as i64),
                None => -1,
            };
            // A lookalike of the anchor plus one inserted word has not earned the move. Keep searching.
            if !(release && anchor_wi >= 0 && !self.relocation_commits(&lock, anchor_wi as usize)) {
                if self.memorization {
                    if let Some((from, _)) = self.after_basmala {
                        let first = &index.words[self.first_word(&lock)];
                        if !(first.surah == from.surah + 1 && first.ayah == 1) && self.frozen.is_none() {
                            self.frozen = self.steady;
                        }
                    }
                }
                self.after_basmala = None;
                let released = if release { vec![self.lost_event(a.event.time_ms, &TraceFn::quiet(TrackerState::Lost))] } else { Vec::new() };
                let rebind = if anchor_wi >= 0 { self.take_jump(anchor_wi, &lock) } else { None };
                self.start_local(&lock, HeardAt::Observed);
                let expected = self.expected_for(a.event.observed[0].word);
                let out = self.emit(PositionEvent { expected: Some(expected), ..a.event }, &a.trace);
                let mut events = released;
                events.extend(rebind);
                events.push(out);
                return events;
            }
        }
        // Between surahs the last position stays on screen, unless nothing locks for a while.
        if let Some(ab) = &mut self.after_basmala {
            ab.1 += 1;
            if ab.1 < WINDOW {
                return Vec::new();
            }
        }
        // Junk that fits nowhere would otherwise favour passages with text before the recited phrase to absorb it.
        if a.event.state == TrackerState::Lost {
            self.keep_last(LOOKBACK);
        }
        if let Some(h) = &self.holding {
            let event = PositionEvent { time_ms: self.now_ms(), ..h.clone() };
            return if self.unchanged(&event) { Vec::new() } else { vec![self.emit(event, &TraceFn::quiet(TrackerState::Locked))] };
        }
        let event = PositionEvent { expected: self.expected_while_lost(), ..a.event };
        if self.unchanged(&event) { Vec::new() } else { vec![self.emit(event, &a.trace)] }
    }

    /// Phoneme by phoneme after the first lock. Local tracking emits one event per change of word or run start. When its
    /// fit degrades, global search over the latest phonemes runs alongside: a distant global lock that holds for
    /// `jumpPhonemes` commits a jump, and nothing fitting anywhere for long enough holds the anchor while the search
    /// continues. `lost` is emitted when that search locks off the anchor, or when the session ends still there.
    fn follow(&mut self, phonemes: &[DecodedPhoneme]) -> Vec<PositionEvent> {
        let index = Arc::clone(&self.index);
        let mut events: Vec<PositionEvent> = Vec::new();
        for ph in phonemes {
            let p = self.token_of(ph).expect("validated token");
            let onset = self.heard_end >= 0 && self.is_pause(self.heard_end, ph.start);
            self.observe(ph);
            // refinements.declaredMove: after a move, the first onset after a pause is judged again against the declared
            // opening and its rivals (`rejudge`); so is the onset after a pause while near rivals hold the contest open.
            let held = self.opening_contest.as_ref().is_some_and(|c| c.held);
            if onset && (self.rejudge == Some(Rejudge::After) || (held && self.declared_move)) {
                if held {
                    self.opening_contest = None;
                }
                self.rejudge = Some(Rejudge::On);
                self.opening.clear();
                self.opening_frames.clear();
                self.onsets.clear();
                self.onset_fits.clear();
                self.opening_end = -1;
            }
            // refinements.declaredStart: the reciter started another ayah that opens like the declared one: the lock on the
            // declared opening is let go, and global search finds where they are; or, when that ayah is near the passage
            // (refinements.declaredMove), the lock moves there on the speech since the onset.
            if let Some(mut contest) = self.opening_contest.take() {
                match self.hear_contest(&mut contest, ph) {
                    ContestResult::Keep => self.opening_contest = Some(contest),
                    ContestResult::Ended => {}
                    ContestResult::Rival(rival) => {
                        self.local = None;
                        self.weak = false;
                        self.pending = None;
                        self.reacquiring = true;
                        let moved = if rival >= 0 { self.rival_lock(rival as usize, contest) } else { None };
                        if let Some(moved) = moved {
                            events.push(moved);
                            continue;
                        }
                    }
                }
            }
            if self.rejudge == Some(Rejudge::On) && self.local.is_some() {
                if let Some(moved) = self.rejudge_onset(ph) {
                    events.push(moved);
                    continue;
                }
            }
            if self.local.is_none() {
                let heard_phrase = self.hear(p, None, f64::NAN);
                if let Some((name, length)) = heard_phrase {
                    self.forget();
                    self.drop_last(length);
                    if name == "basmala" {
                        self.surah_start = true;
                    }
                    if name == "takbir" {
                        self.fatiha_next = true;
                    }
                    continue;
                }
                events.extend(self.reacquire());
                continue;
            }
            let before = self.local.as_ref().unwrap().save();
            self.local.as_mut().unwrap().step(p);
            if self.consonant_confirm || self.rival_hold {
                let w = index.word_at(self.local.as_ref().unwrap().position().offset.saturating_sub(1)) as i64;
                if w == self.word_heard.0 {
                    self.word_heard.1.push(p);
                } else {
                    self.word_heard = (w, vec![p]);
                }
            }
            let step_cost = self.local.as_ref().unwrap().position().step_cost;
            self.step_costs.push(step_cost);
            if self.step_costs.len() > CONFIRM {
                self.step_costs.remove(0);
            }
            let heard_phrase = self.hear(p, Some(before), step_cost);
            if let Some((name, length)) = heard_phrase {
                let from = self.heard_cost.len() - length;
                let cost = self.heard_cost[from..].iter().fold(0.0, |a, b| a + b) / length as f64;
                if cost >= PHRASE_LOCAL_COST {
                    // Not Quran text where we are: rewind the local search to before the phrase, as if it was never heard.
                    if name == "basmala" {
                        // A surah starts, not necessarily the next one: hand over to global search, favouring openings.
                        let last = self.last.as_ref().expect("a lock was reported");
                        self.after_basmala = Some((last.observed[0].word, 0));
                        if self.memorization {
                            self.steady = last.expected;
                        }
                        self.local = None;
                        self.reacquiring = true;
                        self.surah_start = true;
                        self.forget();
                        self.keep_last(0);
                        continue;
                    }
                    let saved = self.heard_state[from].clone().expect("a local state was kept");
                    self.local.as_mut().unwrap().restore(&saved);
                    self.word_heard = (-1, Vec::new());
                    if name == "takbir" {
                        self.fatiha_next = true;
                    }
                    self.after_phrase = true;
                    self.forget();
                    // The phrase is a boundary: global search restarts after it.
                    self.keep_last(0);
                    if let Some(e) = self.local_event(Vec::new()) {
                        events.push(e);
                    }
                    continue;
                }
            }
            let pos = self.local.as_ref().unwrap().position();
            if let Some(relocated) = self.consider_twin(p, &pos) {
                events.push(relocated);
                continue;
            }
            if !self.weak && pos.recent_cost > WEAK_COST {
                self.weak = true;
                self.steady = self.expected_history.first().copied().flatten().or(self.last.as_ref().and_then(|l| l.expected));
            } else if self.weak && pos.recent_cost <= WEAK_COST {
                self.weak = false;
                self.pending = None;
                self.after_phrase = false;
            }
            let mut shortlist: Vec<TraceCandidate> = Vec::new();
            if !self.weak {
                self.keep_last(LOOKBACK);
            } else {
                self.keep_last(WINDOW);
                let a = self.assess_outside_phrases();
                if self.options.trace {
                    shortlist = self.build_trace(&a.trace, None).shortlist;
                }
                match &a.lock {
                    Some(lock) if !self.near(lock, pos.offset) => {
                        let held = match &self.pending {
                            Some((pm, h)) if same_location(pm, lock) => h + 1,
                            _ => 1,
                        };
                        self.pending = Some((lock.clone(), held));
                    }
                    _ => self.pending = None,
                }
                let commit = match &self.pending {
                    Some((pm, held)) if *held >= (if self.after_phrase { 1 } else { self.jump_phonemes }) => {
                        let pm = pm.clone();
                        if self.relocation_commits(&pm, index.word_at(pos.offset.saturating_sub(1))) { Some(pm) } else { None }
                    }
                    _ => None,
                };
                if let Some(pm) = commit {
                    if self.memorization && self.frozen.is_none() {
                        self.frozen = self.steady;
                    }
                    let from_wi = index.word_at(pos.offset.saturating_sub(1)) as i64;
                    if let Some(rebind) = self.take_jump(from_wi, &pm) {
                        events.push(rebind);
                    }
                    self.start_local(&pm, HeardAt::Observed);
                } else if self.pending.is_none()
                    && a.event.state == TrackerState::Lost
                    && pos.recent_cost > self.max_cost
                    && self.observed.len() >= LOST_AFTER
                {
                    // Nothing has committed elsewhere. Keep this anchor until the search locks off it, or the session ends.
                    events.push(self.begin_hold());
                    continue;
                }
            }
            if let Some(e) = self.local_event(shortlist) {
                events.push(e);
            }
            let expected = self.last.as_ref().and_then(|l| l.expected);
            self.expected_history.push(expected);
            if self.expected_history.len() > WEAK_LAG {
                self.expected_history.remove(0);
            }
        }
        events
    }

    /// Trim older phonemes and their posterior rows before evaluation. During ref-v3 acquisition the opening stays
    /// available through a temporary `lost` caused by an early error.
    fn trim_history(&mut self) {
        if self.phrase_cut > 0 {
            if !self.ever_locked {
                self.onset_cut += self.phrase_cut;
            }
            self.keep_last(self.observed.len().saturating_sub(self.phrase_cut));
            self.phrase_cut = 0;
        }
        if self.basmala_heard {
            self.surah_start = true;
        }
        if self.takbir_heard {
            self.fatiha_next = true;
        }
        let keep = if self.last.as_ref().is_some_and(|l| l.state == TrackerState::Lost) && (self.boundary_token.is_none() || self.ever_locked) {
            LOOKBACK
        } else {
            MAX_HISTORY
        };
        if self.observed.len() <= keep {
            return;
        }
        self.keep_last(keep);
        if let Some(first) = self.observed_frames.first() {
            let start = first.0;
            if let Some(p) = &mut self.posteriors {
                p.drop_before(start);
            }
        }
    }

    /// Leading junk (a takbir, a cough) costs every candidate the same insertions, which can hold a stream in
    /// `acquiring` long after the recitation itself is clear. So when the history doesn't lock, try its latest phonemes.
    fn evaluate_suffix(&mut self, fresh: usize) -> Vec<PositionEvent> {
        let keep = WINDOW.max(fresh);
        if self.observed.len() <= keep {
            return Vec::new();
        }
        let saved = (self.observed.clone(), self.observed_conf.clone(), self.observed_frames.clone());
        self.keep_last(keep);
        let a = self.assess_outside_phrases();
        if let Some(lock) = &a.lock {
            self.locked_on = Some(lock.clone());
            if !self.ever_locked && longest_span_at(&self.all_spans, self.last_word(lock)).is_some() {
                self.arm = true;
            }
            return vec![self.emit(a.event, &a.trace)];
        }
        (self.observed, self.observed_conf, self.observed_frames) = saved;
        Vec::new()
    }

    /// One acquisition step: a push's phonemes, or one `acquireMs` cell's, searched globally.
    fn acquire(&mut self, phonemes: &[DecodedPhoneme]) -> Vec<PositionEvent> {
        self.trim_history();
        for ph in phonemes {
            self.observe(ph);
            let p = self.token_of(ph).expect("validated token");
            if let Some((name, _)) = self.hear(p, None, f64::NAN) {
                self.forget();
                self.phrase_cut = self.observed.len();
                self.basmala_heard = self.basmala_heard || name == "basmala";
                self.takbir_heard = self.takbir_heard || name == "takbir";
            }
        }
        let first = self.pushes == 0;
        self.pushes += 1;
        if !first && !self.phrase_list.is_empty() {
            self.collapse_repeat();
        }
        let mut events = self.evaluate(false);
        if self.locked_on.is_none() {
            events.extend(self.evaluate_suffix(phonemes.len()));
        }
        if let Some(locked_on) = self.locked_on.clone() {
            self.lock_event = events.last().cloned();
            self.start_local(&locked_on, HeardAt::Observed);
            self.posteriors = None;
        }
        events
    }

    fn end_local(&mut self) -> Vec<PositionEvent> {
        let time_ms = self.now_ms();
        // The search never committed. The anchor was held; give it up now.
        if self.holding.is_some() {
            self.holding = None;
            return vec![self.lost_event(time_ms, &TraceFn::quiet(TrackerState::Lost))];
        }
        // Nothing followed the lock: its event, with the global search's trace, is still the answer.
        if self.local.is_some() && !self.emitted_since_lock {
            let mut e = settled(self.lock_event.as_ref().expect("a lock event"));
            e.time_ms = time_ms;
            if let Some(t) = &mut e.trace {
                t.transition = TrackerTransition { from: Some(TrackerState::Locked), to: TrackerState::Locked };
            }
            return vec![e];
        }
        let mut fin = settled(self.last.as_ref().expect("a lock was reported"));
        fin.time_ms = time_ms;
        if self.options.trace {
            let t = self.build_trace(&TraceFn::quiet(fin.state), Some(fin.state));
            fin.trace = Some(t);
        }
        vec![fin]
    }

    fn reach_end(&self, offset: usize) -> usize {
        self.index.phonemes.len().min(offset + FIT_REACH)
    }

    /// refinements.declaredStart: every ayah's opening, sorted by the reference text a fit of it reads. Built once.
    fn openings(&mut self) -> Openings {
        if self.openings.is_none() {
            self.openings = Some(Arc::new(ayah_openings(&self.index)));
        }
        Arc::clone(self.openings.as_ref().unwrap())
    }

    /// A word as written, without the marks the mushaf's orthography adds to it (the tatweel, the madd sign, the small
    /// high and low letters and the pause signs), with the dagger alif written as an alif: so تَبَٰرَكَ and تَبَارَكَ, or
    /// ٱلَّذِىٓ before a hamza and ٱلَّذِى, are one word. An index without the text compares phonemes alone.
    fn written_as(&self, wi: usize) -> Option<String> {
        let t = self.index.word_text.get(wi)?;
        Some(
            t.chars()
                .filter(|&c| !matches!(c, '\u{640}' | '\u{653}' | '\u{6d6}'..='\u{6ed}'))
                .map(|c| if c == '\u{670}' { '\u{627}' } else { c })
                .collect(),
        )
    }

    fn sounds_of(&self, wi: usize) -> &[char] {
        let w = &self.index.words[wi];
        &self.index.phonemes[w.start..w.end]
    }

    /// refinements.declaredStart: how many of the declared opening's first spoken words the ayah opening at `offset`
    /// shares with it, as far as a fit reads (`FIT_REACH`): word for word, the same word as written (`written_as`) or the
    /// same sounds; or the same sounds split into other words, ending together at a word's end (وَإِن مَّا and وَإِمَّا).
    /// 0 when their first words differ.
    fn shared_with(&mut self, offset: usize) -> usize {
        if let Some(&n) = self.shared_words.get(&offset) {
            return n;
        }
        let index = Arc::clone(&self.index);
        let reach = self.reach_end(self.declared_offset as usize);
        let mut n = 0usize;
        let (mut a, mut b) = (self.declared_first, index.word_at(offset) as i64);
        while a >= 0 && b >= 0 && index.words[a as usize].start < reach {
            let text = self.written_as(a as usize);
            if (text.is_none() || text != self.written_as(b as usize)) && self.sounds_of(a as usize) != self.sounds_of(b as usize) {
                break;
            }
            n += 1;
            a = self.spoken_step(a, 1);
            b = self.spoken_step(b, 1);
        }
        let mut ours: Vec<char> = Vec::new();
        let mut theirs: Vec<char> = Vec::new();
        let (mut a, mut b, mut k) = (self.declared_first, index.word_at(offset) as i64, 0usize);
        while a >= 0 && index.words[a as usize].start < reach {
            if ours.len() <= theirs.len() {
                ours.extend_from_slice(self.sounds_of(a as usize));
                a = self.spoken_step(a, 1);
                k += 1;
            } else if b >= 0 {
                theirs.extend_from_slice(self.sounds_of(b as usize));
                b = self.spoken_step(b, 1);
            } else {
                break;
            }
            let length = ours.len().min(theirs.len());
            if ours[..length] != theirs[..length] {
                break;
            }
            if ours.len() == theirs.len() {
                n = n.max(k);
            }
        }
        self.shared_words.insert(offset, n);
        n
    }

    /// refinements.declaredStart: the declared opening's spoken word `k` words after its first (its first for k <= 0).
    fn declared_word(&self, k: i64) -> i64 {
        let mut wi = self.declared_first;
        let mut i = 0;
        while i < k && self.spoken_step(wi, 1) >= 0 {
            wi = self.spoken_step(wi, 1);
            i += 1;
        }
        wi
    }

    /// An onset's fit of the rival opening at `start`, made the first time it is sought.
    fn rival_fit<'a>(&self, fits: &'a mut OnsetFits, start: usize) -> &'a mut GrowingFit {
        let index = &self.index;
        let end = self.reach_end(start);
        fits.rivals.entry(start).or_insert_with(|| growing_fit(Arc::clone(&index.phonemes), start, end))
    }

    /// One rival in `contest_limit`: it is in play while its fit of the speech is under `bar`; true when it shares
    /// `floor` words or fewer.
    #[allow(clippy::too_many_arguments)]
    fn in_play(&self, fits: &mut OnsetFits, start: usize, shared: f64, fewest: &mut f64, bar: f64, text: &[char], floor: f64) -> bool {
        if start as i64 == self.declared_ayah || shared >= *fewest {
            return false;
        }
        match grow(self.rival_fit(fits, start), text, bar) {
            Some(r) if r < bar => {
                *fewest = shared;
                *fewest <= floor
            }
            _ => false,
        }
    }

    /// refinements.declaredStart: the fewest of the declared opening's words that a rival in play shares with it
    /// (`shared_with`), or Infinity when no rival is in play. A rival is in play while its fit of an onset's speech `text`
    /// is less than `DISTINCT` worse than the declared opening's fit (cost `cost`), or better. Every ayah's opening in the
    /// mushaf is a rival (`ayah_openings`): `fit_bounds` finds the ones whose fit of the speech may come within the bar,
    /// cheapest first, and each that shares fewer words than the fewest so far is then fitted as the declared opening is.
    /// It stops at the first one in play that shares `floor` words or fewer. With `declaredLeadIn`, every word of the
    /// lead-in tail inside its ayah (`lead_starts`) is a rival too, fitted from its first phoneme as an opening is, that
    /// shares no word.
    ///
    /// Half an edit, not the commit margin global search needs for its own lock: the passage is declared, so its opening
    /// needs only to fit the speech better than any other ayah the reciter may be starting at, not to stand out from the
    /// whole Qur'an. A fit's cost only grows as it hears more, so a rival whose fit of part of the speech already reaches
    /// the bar is grown no further.
    fn contest_limit(&mut self, fits: &mut OnsetFits, cost: f64, text: &[char], floor: f64) -> f64 {
        let bar = cost + DISTINCT;
        let mut fewest = f64::INFINITY;
        let openings = self.openings();
        let found = fit_bounds(&self.index.phonemes, &openings, &|o| self.reach_end(o), text, bar);
        for fb in found {
            let shared = self.shared_with(fb.start) as f64;
            if self.in_play(fits, fb.start, shared, &mut fewest, bar, text, floor) {
                return fewest;
            }
        }
        for k in 0..self.lead_starts.len() {
            let start = self.lead_starts[k];
            if self.in_play(fits, start, 0.0, &mut fewest, bar, text, floor) {
                return fewest;
            }
        }
        fewest
    }

    /// refinements.declaredMove: the rival opening at phoneme offset `offset` is near the passage: from the lead-in tail
    /// to `NEAR_AYAHS` ayahs past the passage's end (`near_end`).
    fn near_declared(&self, offset: usize) -> bool {
        let wi = self.index.word_at(offset) as i64;
        self.lead_tail.is_some_and(|(from, _)| wi >= from as i64 && wi <= self.near_end)
    }

    /// refinements.declaredStart: another ayah's opening (or, with `declaredLeadIn`, a word of the lead-in tail) fits the
    /// onset's speech `text` better than the declared opening's fit (`cost`) by at least an edit: the reciter is saying
    /// that ayah. Gives its offset, or -1 for none. With `declaredMove`, a rival near the passage (`near_declared`) when
    /// there is one, once it stands apart: the one near rival within `DISTINCT` of the best. While two or more fit alike,
    /// the speech has not told them apart, and the order of the mushaf does not tell which one the reciter is saying (a
    /// lead-in from before the passage, or a later start, opens alike): `HELD`, the contest stays open. Past what a fit
    /// reads (`FIT_REACH`), the last before the declared ayah, else the first after it.
    fn rival_ahead(&mut self, fits: &mut OnsetFits, cost: f64, text: &[char]) -> i64 {
        let bar = cost - self.min_separation * UNIT;
        if bar <= 0.0 {
            return -1;
        }
        let mut found: i64 = -1;
        let mut near: Vec<(usize, f64)> = Vec::new();
        let openings = self.openings();
        let bounds = fit_bounds(&self.index.phonemes, &openings, &|o| self.reach_end(o), text, bar);
        let starts: Vec<usize> = bounds.iter().map(|b| b.start).chain(self.lead_starts.iter().copied()).collect();
        for start in starts {
            if start as i64 == self.declared_ayah {
                continue;
            }
            let rival = grow(self.rival_fit(fits, start), text, bar);
            let Some(rival) = rival else { continue };
            if rival >= bar {
                continue;
            }
            if !self.declared_move {
                return start as i64;
            }
            if found < 0 {
                found = start as i64;
            }
            if self.near_declared(start) {
                near.push((start, rival));
            }
        }
        if near.is_empty() {
            return found;
        }
        let best = near.iter().fold(f64::INFINITY, |a, r| js::min(a, r.1));
        let alike: Vec<usize> = near.iter().filter(|r| r.1 < best + DISTINCT).map(|r| r.0).collect();
        if alike.len() == 1 {
            return alike[0] as i64;
        }
        if text.len() < FIT_REACH {
            return HELD;
        }
        let before: Vec<usize> = alike.iter().copied().filter(|&s| (s as i64) < self.declared_offset).collect();
        if let Some(&m) = before.iter().max() { m as i64 } else { *alike.iter().min().unwrap() as i64 }
    }

    /// refinements.declaredStart: the take's opening contest hears phoneme `ph`. `Keep` while the lock holds; `Ended` when
    /// no rival is in play any more; `Rival(offset)` when the lock is to be let go: the offset of the rival opening the
    /// reciter is saying, if the lock is to move there (`declaredMove`: a rival near the passage, `near_declared`), else
    /// -1: global search finds them.
    fn hear_contest(&mut self, c: &mut OpeningContest, ph: &DecodedPhoneme) -> ContestResult {
        c.text.push(self.token_of(ph).expect("validated token"));
        c.frames.push(Frame { start: ph.start, end: ph.end, conf: ph.conf });
        let n = c.text.len();
        let cost = grow(&mut c.fits.declared, &c.text, f64::INFINITY);
        let fails = cost.is_none_or(|c| c / UNIT / n as f64 > CONFIRM_COST);
        // With declaredMove, a declared opening that no longer fits still yields to a near rival that fits as a landing must.
        let rival: i64 = if !fails {
            self.rival_ahead(&mut c.fits, cost.unwrap(), &c.text)
        } else if self.declared_move {
            let bar = js::min(cost.unwrap_or(f64::INFINITY), CONFIRM_COST * UNIT * n as f64 + self.min_separation * UNIT);
            self.rival_ahead(&mut c.fits, bar, &c.text)
        } else {
            -1
        };
        // Near rivals that fit alike: the contest stays open, the declared words shown as far as they all share them.
        c.held = rival == HELD;
        if c.held {
            return ContestResult::Keep;
        }
        if fails || rival >= 0 {
            return ContestResult::Rival(if self.declared_move && rival >= 0 && self.near_declared(rival as usize) { rival } else { -1 });
        }
        let shared = if n >= FIT_REACH { f64::INFINITY } else { self.contest_limit(&mut c.fits, cost.unwrap(), &c.text, -1.0) };
        if shared == f64::INFINITY {
            return ContestResult::Ended;
        }
        c.shows = c.shows.max(self.declared_word(shared as i64 - 1));
        ContestResult::Keep
    }

    /// Fits the declared opening from its first phoneme, strictly, with the speech `text`.
    fn fit_at(&self, offset: usize, text: &[char]) -> Option<super::fuzzy::SpanAlignment> {
        align_substring(&self.index.phonemes, offset, self.reach_end(offset), text, |o| o == offset, &AlignOptions { conf: None, strict_start: true })
    }

    /// refinements.declaredStart: the declared opening, once the speech from some onset (leading phrases set aside) fits it
    /// from its first phoneme as a landing must (`CONFIRM_COST` per phoneme), no phrase still being said fits it as well,
    /// and every rival opening in play shares at least its first word (`contest_limit`). Onsets are tried oldest first:
    /// the most speech that fits.
    fn declared_lock(&mut self) -> Option<DeclaredLock> {
        for k in 0..self.onsets.len() {
            let said: Vec<char> = self.opening[self.onsets[k]..].to_vec();
            let cut = self.leading_phrases(&said, &self.opening_phrases);
            let text: Vec<char> = said[cut..].to_vec();
            let n = text.len();
            if n < self.declared_floor || n > WINDOW {
                continue;
            }
            // The onset's speech only grows while the leading phrases set aside stay the same.
            let mut fits = match self.onset_fits[k].take() {
                Some(f) if f.cut == cut => f,
                _ => OnsetFits {
                    cut,
                    rivals: HashMap::new(),
                    declared: growing_fit(Arc::clone(&self.index.phonemes), self.declared_offset as usize, self.reach_end(self.declared_offset as usize)),
                    phrases: self.opening_phrases.iter().map(|phrase| growing_fit(Arc::clone(&phrase.p), 0, phrase.p.len())).collect(),
                    other: None,
                },
            };
            let found = self.declared_try(k, cut, &text, &mut fits);
            match found {
                None => self.onset_fits[k] = Some(fits),
                Some((m, shared)) => {
                    let base = self.onsets[k] + cut;
                    let contest = if shared == f64::INFINITY {
                        None
                    } else {
                        Some(OpeningContest {
                            fits,
                            text: text.clone(),
                            frames: self.opening_frames[base..].to_vec(),
                            shows: self.declared_word(shared as i64 - 1),
                            lit: BTreeSet::new(),
                            held: false,
                        })
                    };
                    return Some(DeclaredLock { m, n, base, contest });
                }
            }
        }
        None
    }

    /// The body of `declared_lock` for one onset: the match and the fewest words a rival in play shares, or `None` to try
    /// the next onset.
    fn declared_try(&mut self, k: usize, cut: usize, text: &[char], fits: &mut OnsetFits) -> Option<(Match, f64)> {
        let n = text.len();
        // Speech said before a pause that does not fit the opening as a landing must (`DECLARED_MIN` phonemes or more) was
        // not the opening: if the reciter has begun it, they began after the pause, at an onset tried in its turn. Fitted
        // with it, that speech would count as insertions, and every rival within an edit of so poor a fit would be sought.
        if k + 1 < self.onsets.len() && fits.other.is_none() {
            let upto = (self.onsets[k + 1] as i64 - self.onsets[k] as i64 - cut as i64).max(0) as usize;
            let before = &text[..upto.min(text.len())];
            let mut lead = growing_fit(Arc::clone(&self.index.phonemes), self.declared_offset as usize, self.reach_end(self.declared_offset as usize));
            for &p in before {
                lead.push(p);
            }
            let c = lead.cost();
            fits.other = Some(before.len() >= DECLARED_MIN && c.is_none_or(|c| c / UNIT / before.len() as f64 > CONFIRM_COST));
        }
        if fits.other == Some(true) {
            return None;
        }
        let cost = grow(&mut fits.declared, text, f64::INFINITY)?;
        if cost / UNIT / n as f64 > CONFIRM_COST {
            return None;
        }
        for fit in fits.phrases.iter_mut() {
            let b = grow(fit, text, f64::INFINITY);
            if b.is_some_and(|b| b <= cost) {
                return None;
            }
        }
        // The whole alignment, for the path a lock reports: only once the speech is about to lock.
        let a = self.fit_at(self.declared_offset as usize, text)?;
        if a.start as i64 != self.declared_offset || a.per > self.max_per {
            return None;
        }
        // A rival in play whose first word differs: the first word is not yet told apart.
        let shared = self.contest_limit(fits, cost, text, 0.0);
        if shared == 0.0 {
            return None;
        }
        Some((Match::plain(a.start, a.end - a.start, a.cost, a.per, 0.0, a.path), shared))
    }

    /// refinements.declaredStart: one phoneme heard before the first lock. A pause before it opens a new onset. Onsets whose
    /// speech (leading phrases set aside) can no longer fit within a window are dropped, with the speech before the
    /// oldest one left, so the search before the first lock stays bounded however long the reciter speaks elsewhere.
    fn hear_opening(&mut self, ph: &DecodedPhoneme) {
        if self.opening_end < 0 || self.is_pause(self.opening_end, ph.start) {
            self.onsets.push(self.opening.len());
            self.onset_fits.push(None);
        }
        self.opening_end = ph.end;
        if self.onsets.is_empty() {
            return;
        }
        self.opening.push(self.token_of(ph).expect("validated token"));
        self.opening_frames.push(Frame { start: ph.start, end: ph.end, conf: ph.conf });
        while !self.onsets.is_empty() && self.opening.len() - self.onsets[0] > WINDOW + self.longest_phrase {
            self.onsets.remove(0);
            self.onset_fits.remove(0);
        }
        let keep = self.onsets.first().copied().unwrap_or(self.opening.len());
        if keep > 0 {
            self.opening.drain(..keep);
            self.opening_frames.drain(..keep);
            for o in &mut self.onsets {
                *o -= keep;
            }
        }
    }

    /// refinements.declaredStart: lock on the declared opening, as an acquisition lock would, and hand over to local search.
    fn opening_lock(&mut self, lock: DeclaredLock, mid_take: bool) -> PositionEvent {
        let DeclaredLock { m, n, base, contest } = lock;
        let frames: Vec<Frame> = self.opening_frames.clone();
        let heard_at = HeardAt::Frames { frames: &frames, base };
        let mut word = self.lock_word(&m, heard_at);
        // The phoneme that told the declared opening apart may be the first of its next word: the lock shows the word that
        // was heard, and the next one shows as the local search hears it, so each shows as it is said.
        if word as i64 > self.declared_first
            && word == self.last_word(&m)
            && self.lock_entry(&m, heard_at).matches < ADVANCE_MATCHES
            && self.spoken_step(word as i64, -1) >= self.first_word(&m) as i64
        {
            word = self.spoken_step(word as i64, -1) as usize;
        }
        let shown = match &contest {
            Some(c) => (word as i64).min(c.shows) as usize,
            None => word,
        };
        let end = self.ref_(shown);
        let cost = m.cost / UNIT / n as f64;
        let confidence = js::max(0.0, 1.0 - m.per / self.max_per) * js::max(0.0, 1.0 - cost / self.max_cost);
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: self.index.version.clone(),
            expected: Some(self.expected_for(end)),
            observed: vec![PositionCandidate {
                word: end,
                span: WordSpan { start: self.ref_(self.first_word(&m)), end },
                confidence,
                cost,
                per: m.per,
                prefix: None,
            }],
            state: TrackerState::Locked,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: None,
            trace: None,
            hypotheses: None,
        };
        if longest_span_at(&self.all_spans, self.last_word(&m)).is_some() {
            self.arm = true;
        }
        if let Some(h) = &mut self.hyps {
            h.reset();
        }
        let out = self.emit(event, &TraceFn::quiet(TrackerState::Locked));
        self.lock_event = Some(out.clone());
        self.start_local(&m, heard_at);
        self.opening_contest = contest;
        // What the lock put on the page, sent before the contest was the tracker's.
        if let Some(c) = &mut self.opening_contest {
            page_lit(&self.index, c, &out);
        }
        if !mid_take {
            // The opening's phonemes never went through `observe`: the next phoneme's pause test is against the last of them.
            self.heard_end = self.opening_end;
            self.posteriors = None;
        }
        self.cell.clear();
        self.opening.clear();
        self.opening_frames.clear();
        self.onsets.clear();
        self.onset_fits.clear();
        out
    }

    /// refinements.declaredMove: the reciter is saying the rival opening at `offset`, near the passage, that the take's
    /// opening `contest` let go for: lock there on the speech heard since the contest's onset, as `opening_lock` locks the
    /// declared opening, and hand over to local search. The lock names in `withdrawn` the declared words shown since the
    /// declared lock that its run does not cover. `None` when that speech does not fit the rival as a lock must: global
    /// search finds the reciter, as after any wrong lock. The move withdraws only declared words the page showed, and the
    /// first onset after a pause is judged again (`rejudge_onset`).
    fn rival_lock(&mut self, offset: usize, contest: OpeningContest) -> Option<PositionEvent> {
        let OpeningContest { text, frames, lit, .. } = contest;
        let a = self.fit_at(offset, &text)?;
        if a.start != offset || a.per > self.max_per {
            return None;
        }
        let m = Match::plain(a.start, a.end - a.start, a.cost, a.per, 0.0, a.path);
        let heard_at = HeardAt::Frames { frames: &frames, base: 0 };
        let word = self.lock_word(&m, heard_at);
        let end = self.ref_(word);
        let cost = m.cost / UNIT / text.len() as f64;
        let confidence = js::max(0.0, 1.0 - m.per / self.max_per) * js::max(0.0, 1.0 - cost / self.max_cost);
        let mut withdrawn: Vec<WordRef> = Vec::new();
        for &wi in &lit {
            if wi >= self.first_word(&m) as i64 && wi <= word as i64 {
                continue;
            }
            withdrawn.push(self.ref_(wi as usize));
        }
        let event = PositionEvent {
            v: EVENT_SCHEMA_VERSION,
            time_ms: self.now_ms(),
            reference_version: self.index.version.clone(),
            expected: Some(self.expected_for(end)),
            observed: vec![PositionCandidate {
                word: end,
                span: WordSpan { start: self.ref_(self.first_word(&m)), end },
                confidence,
                cost,
                per: m.per,
                prefix: None,
            }],
            state: TrackerState::Locked,
            hold: None,
            relocated: None,
            span_hold: None,
            withdrawn: if withdrawn.is_empty() { None } else { Some(withdrawn) },
            trace: None,
            hypotheses: None,
        };
        let out = self.emit(event, &TraceFn::quiet(TrackerState::Locked));
        self.lock_event = Some(out.clone());
        // The speech heard is the rival's: none of it is a phrase to set aside from the run that reads it.
        self.forget();
        self.start_local(&m, heard_at);
        self.rejudge = Some(Rejudge::After);
        self.moved_start = self.first_word(&m) as i64;
        self.moved_word = word as i64;
        Some(out)
    }

    /// refinements.declaredMove: a move is made on one onset's speech, so the first onset after a pause that follows it is
    /// judged again against the declared opening and its rivals, as the take's first is (`hear_opening`, `declared_lock`),
    /// while the local search goes on from the move. When the declared opening locks on that onset, the run shown does not
    /// already cover its first word, and the run the move started has not read on in order into that speech (an ayah the
    /// same as the declared one may follow the moved-to one: 109:5 after 109:4, with 109:3 declared), the lock goes there
    /// (`opening_lock`): the reciter's run lights the declared ayah from its first word. The look ends with that lock, with
    /// any other, or once the onset's speech is longer than a lock reads (`WINDOW`).
    fn rejudge_onset(&mut self, ph: &DecodedPhoneme) -> Option<PositionEvent> {
        self.hear_opening(ph);
        let lock = self.declared_lock();
        if lock.is_none() && self.opening.len() <= WINDOW {
            return None;
        }
        self.rejudge = None;
        let shown = self.last.as_ref().filter(|l| l.state == TrackerState::Locked).and_then(|l| l.observed.first()).cloned();
        let index = Arc::clone(&self.index);
        let covers = shown.as_ref().is_some_and(|s| (word_of(&index, &s.span.start) as i64) <= self.declared_first && (word_of(&index, &s.word) as i64) >= self.declared_first);
        let read_on = shown.as_ref().is_some_and(|s| word_of(&index, &s.span.start) as i64 == self.moved_start && word_of(&index, &s.word) as i64 > self.moved_word);
        if let (Some(lock), false, false) = (lock, covers, read_on) {
            self.local = None;
            self.weak = false;
            self.pending = None;
            return Some(self.opening_lock(lock, true));
        }
        self.opening.clear();
        self.opening_frames.clear();
        self.onsets.clear();
        self.onset_fits.clear();
        None
    }

    /// `trackerInput`'d evidence in, `position` events out. `Err` is upstream's thrown `EvidenceError`.
    pub fn push(&mut self, evidence: &PhonemeEvidence) -> Result<Vec<EngineEvent>, EvidenceError> {
        Ok(self.push_phonemes(evidence)?.into_iter().map(EngineEvent::Position).collect())
    }

    /// The take is over: the final event.
    pub fn end(&mut self) -> Vec<EngineEvent> {
        self.end_take().into_iter().map(EngineEvent::Position).collect()
    }

    fn push_phonemes(&mut self, evidence: &PhonemeEvidence) -> Result<Vec<PositionEvent>, EvidenceError> {
        let (evidence, boundaries) = split_boundaries(evidence, self.boundary_token);
        let evidence: &PhonemeEvidence = &evidence;
        if !boundaries.is_empty() {
            let mut all = self.boundary_frames.clone();
            all.extend(boundaries);
            let from = all.len().saturating_sub(512);
            self.boundary_frames = all[from..].to_vec();
        }
        self.validate(evidence)?;
        self.frame_ms = Some(evidence.frame_ms);
        let frame_ms = evidence.frame_ms;
        if evidence.posteriors.is_some() {
            self.with_posteriors = true;
        } else {
            self.decoded_only = true;
        }
        if self.local.is_some() || self.reacquiring {
            return Ok(self.follow(&evidence.phonemes));
        }
        if let Some(p) = &evidence.posteriors {
            let size = self.index.tokens.len();
            let boundary_id = self.boundary_id;
            self.posteriors.get_or_insert_with(|| PosteriorFrames::new(size, boundary_id)).append(p)?;
        }
        let opens = self.declared_offset >= 0 && !self.ever_locked;
        let mut events: Vec<PositionEvent> = Vec::new();
        let phs = &evidence.phonemes;
        let acquire_ms = self.options.acquire_ms.filter(|&m| m != 0.0);
        // Phonemes in time order: the acquisition cells a phoneme closes are searched before the declared opening hears
        // it, so the events don't depend on how the caller chunks evidence.
        for i in 0..phs.len() {
            if let Some(ms) = acquire_ms {
                let at = ((phs[i].start as f64 * frame_ms) / ms).floor() as i64;
                while at > self.cell_at && self.local.is_none() {
                    let cell = std::mem::take(&mut self.cell);
                    events.extend(self.acquire(&cell));
                    self.cell_at += 1;
                }
                if self.local.is_some() {
                    events.extend(self.follow(&phs[i..]));
                    return Ok(events);
                }
            }
            if opens && !self.ever_locked {
                self.hear_opening(&phs[i]);
                if let Some(lock) = self.declared_lock() {
                    self.last_frame = self.last_frame.max(phs[i].end + 1);
                    let event = self.opening_lock(lock, false);
                    events.push(event);
                    events.extend(self.follow(&phs[i + 1..]));
                    return Ok(events);
                }
            }
            if acquire_ms.is_some() {
                self.cell.push(phs[i].clone());
            }
        }
        let Some(ms) = acquire_ms else {
            return Ok(self.acquire(&evidence.phonemes));
        };
        let complete = match evidence.decoded_to {
            None => 0,
            Some(d) => ((d as f64 * frame_ms) / ms).floor() as i64,
        };
        while complete > self.cell_at && self.local.is_none() {
            let cell = std::mem::take(&mut self.cell);
            events.extend(self.acquire(&cell));
            self.cell_at += 1;
        }
        Ok(events)
    }

    fn end_take(&mut self) -> Vec<PositionEvent> {
        if self.local.is_none() && !self.reacquiring {
            let cell = std::mem::take(&mut self.cell);
            let mut events = if cell.is_empty() { Vec::new() } else { self.acquire(&cell) };
            events.extend(if self.local.is_some() { self.end_local() } else { self.evaluate(true) });
            return events;
        }
        self.end_local()
    }
}

/// How `hear_contest` left the take's opening contest.
enum ContestResult {
    /// The lock holds; the contest goes on.
    Keep,
    /// No rival is in play any more (or the speech outran a fit's reach): the contest is over, the lock stays.
    Ended,
    /// The lock is let go; `>= 0` is the rival opening to move to, `-1` leaves it to global search.
    Rival(i64),
}

struct LockEntry {
    matches: usize,
    consonants: usize,
    weak: bool,
}

fn same_location(a: &Match, b: &Match) -> bool {
    a.offset <= b.offset + b.length && b.offset <= a.offset + a.length
}

/// A JS number as its string (`${x}`): no `.0` on a whole number.
fn js_num(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e21 { format!("{}", x as i64) } else { format!("{x}") }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn margin_is_wide_for_short_spans() {
        assert_eq!(commit_margin(0.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 30.0);
        assert_eq!(commit_margin(10.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 3.0);
        assert_eq!(commit_margin(100.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 1.0);
    }

    #[test]
    fn an_edit_that_explains_the_heard_text_is_found() {
        // Margin is 1 plain edit from 30 heard phonemes on; one dropped phoneme is one edit.
        let base = "بتثجحخدذرزسشصضطظعغفقكلمنهوي".repeat(2);
        let written = c(&base);
        let heard: Vec<char> = written.iter().enumerate().filter(|&(i, _)| i != 5).map(|(_, &x)| x).collect();
        let edited = heard.clone();
        let fit = issue_drop_fit(&written, &edited, &heard, MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE).unwrap();
        assert!(fit.explains, "{fit:?}");
        assert_eq!(fit.edited, 0.0);
        assert!(anchor_fit_cost(&[], &heard).is_none());
        assert!(insertion_drop_fit(&written, &heard, &[], MISFIT_MAX_COST, 1.0, 30.0).is_none());
    }
}
