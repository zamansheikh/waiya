//! Upstream `src/engine/checker.ts`: decides memorization mistakes (wrong, omitted, added words, skipped passages) from
//! decoded phoneme evidence and the tracker's position events, and emits `checker` events.
//!
//! Upstream's `createChecker` is one closure over ~60 `let`/`const` variables and ~80 nested functions. Here the
//! variables are the fields of [`Checker`] and the nested functions are its methods, in upstream's order; the long
//! ones live in the child modules (`align`, `judge`, `support`, `evaluate`, `pronounce`) so no file is a monolith.
//! Word, phoneme-offset, observation and frame indices are `i64` (upstream uses `-1` as "none" throughout and mixes
//! them in arithmetic); `ref` is `index.phonemes`, a `char` slice, and phoneme strings are `String`s of those chars.
//!
//! Differences from upstream's text, none of them observable: `align`'s DP table cache (`dp`) is not kept (every call
//! fills the whole table, which gives the same values), and the per-index `WeakMap` caches (`maddSites`,
//! `formulaSlots`, `lexicalWords`) are built once per checker.

// The port keeps upstream's statement shapes (docs/PORTING.md), so these style lints stay off for the checker.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::too_many_arguments,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::int_plus_one,
    clippy::unnecessary_sort_by,
    clippy::unnecessary_unwrap,
    clippy::double_ended_iterator_last,
    clippy::manual_range_contains,
    clippy::unnecessary_to_owned,
    clippy::collapsible_match
)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use super::ctc::PosteriorFrames;
use super::duration::{DelayedDurations, DurationConfig, DurationRatio};
use super::events::{CheckerEvent, CheckerState, EngineEvent, ErrorClass, MemorizationErrorClass, WordRef, EVENT_SCHEMA_VERSION};
use super::evidence::PhonemeEvidence;
use super::fuzzy::{UNIT, CONSONANTS};
use super::gating::{GatingConfig, GatingEnabled};
use super::listener_channel::LISTENER_CHANNEL;
use super::madd_drops::{madd_sites, MaddSites};
use super::formula_slots::formula_slots;
use super::multihead::{split_boundaries, HeadFrames};
use super::noisy_channel::{channel_from_counts, Channel, ChannelCounts};
use super::parallel_phrases::{letter_skeleton, parallel_paths};
use super::pronunciation::PronunciationConfig;
use super::reference::{normalize_phonemes_for_reference, PhraseAsset, ReferenceIndex};
use super::slot_spans::{slot_spans, span_id, SlotSpan};
use super::checker_lexical::{lexical_words, LexicalWords};
use crate::js;

mod align;
mod evaluate;
mod judge;
mod pronounce;
mod support;

/// `policy.confirm`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Confirm {
    /// `{ after: "delay", ms }`
    Delay { ms: f64 },
    /// `{ after: "next-word" }`
    NextWord,
}

/// `policy.localWindow?: boolean | { nats: number }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LocalWindow {
    On(bool),
    Nats(f64),
}

/// Upstream's `CheckerRefinements`. `omission_due` is on unless set `Some(false)`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CheckerRefinements {
    pub omission_due: Option<bool>,
}

/// Upstream's `CheckerPolicy`; every field is optional (`None` is upstream's `undefined`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CheckerPolicy {
    /// Default `{ after: "delay", ms: 2500 }`.
    pub confirm: Option<Confirm>,
    /// Default false.
    pub count_resolved: Option<bool>,
    /// Default 0.6.
    pub min_confidence: Option<f64>,
    /// Default on.
    pub local_window: Option<LocalWindow>,
    /// Default true.
    pub finalise_free: Option<bool>,
    pub refinements: Option<CheckerRefinements>,
}

/// `v2.boundaryWindows?: boolean | { snapFrames?, maxWindows? }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoundaryWindowsOption {
    On(bool),
    Config { snap_frames: Option<i64>, max_windows: Option<usize> },
}

/// `v2.durations?: boolean | DurationConfig`.
#[derive(Debug, Clone)]
pub enum DurationsOption {
    On(bool),
    Config(DurationConfig),
}

/// Upstream's `CheckerV2Options`.
#[derive(Debug, Clone, Default)]
pub struct CheckerV2Options {
    pub gating: Option<GatingConfig>,
    pub boundary_windows: Option<BoundaryWindowsOption>,
    pub verify_skips: Option<bool>,
    pub declared_flank_anchor: Option<bool>,
    pub occurrences: Option<bool>,
    pub durations: Option<DurationsOption>,
}

/// Upstream's `SeamInsertionCandidate`.
#[derive(Debug, Clone, PartialEq)]
pub struct SeamInsertionCandidate {
    pub word: i64,
    pub said: String,
    pub from_frame: i64,
    pub to_frame: i64,
    pub seam_from_frame: i64,
    pub seam_to_frame: i64,
    pub prefix_frame: Option<i64>,
}

/// `mode?: "memorization" | "pronunciation"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckerMode {
    #[default]
    Memorization,
    Pronunciation,
}

/// `passage?: { from: WordRef; to: WordRef }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclaredPassage {
    pub from: WordRef,
    pub to: WordRef,
}

/// Upstream's `CheckerOptions`.
#[derive(Default)]
pub struct CheckerOptions {
    pub v2: Option<CheckerV2Options>,
    /// Auxiliary listener evidence may veto only posterior-certified seam spellings.
    pub seam_insertion: Option<Box<dyn Fn(&SeamInsertionCandidate) -> bool + Send + Sync>>,
    pub policy: Option<CheckerPolicy>,
    /// Non-Quran phrases: an inserted block that is one of these (or a basmala) is not an added word.
    pub phrases: Option<PhraseAsset>,
    pub passage: Option<DeclaredPassage>,
    /// Listener confusion counts; the scored build uses `LISTENER_CHANNEL`.
    pub channel: Option<ChannelCounts>,
    pub mode: Option<CheckerMode>,
    pub pronunciation: Option<PronunciationConfig>,
}

/// Leaving the current place for any word start in the window: a restart or repeat (back) or a skip (ahead).
pub(crate) const JUMP: f64 = 2.0 * UNIT;
/// Per phoneme of evidence before the lock span that the alignment may drop as leading junk.
pub(crate) const LEAD: f64 = 1.0;
/// Per phoneme of a non-Quran phrase, far below any edit: where the written words fit the same phonemes as well, they
/// are the words. A waqf ending like ٱلْعَـٰلَمِينَ passes for آمين, and a free phrase there lets a skip take the word.
/// Only between words: a phrase inside a word would let a false start and a clipped retake share one visit around it.
pub(crate) const PHRASE: f64 = 1.0 / 64.0;
/// A word is wrong above this weighted cost per reference phoneme it covers, with at least `MIN_WRONG_EDITS` plain edits.
pub(crate) const WRONG: f64 = 0.3;
/// Memorization costs: a different word changes consonants (`CONSONANTS`). Vowels, madd and the marks for qalqalah and
/// ghunna cost `SOFT` to change; a sound held longer or shorter (beside the same sound) costs `HELD`. Consonant edits
/// are hard.
pub(crate) const SOFT: f64 = 3.0;
pub(crate) const HELD: f64 = 2.0;
/// A wrong word needs this many hard edits, or one in a word with at most one consonant.
pub(crate) const MIN_HARD: i64 = 2;
/// Inserted phonemes between two words that make an added word.
pub(crate) const MIN_ADDED: i64 = 3;
/// A visit counts as reciting the word once it covers this share of it; less is a cut-off attempt.
pub(crate) const MIN_COVERAGE: f64 = 0.5;
/// Matched phonemes past an error's word that make the next word's onset.
pub(crate) const ONSET: i64 = 3;
/// Phonemes kept while not anchored, to align from the lock span's start.
pub(crate) const HISTORY: usize = 160;
/// Phonemes kept when the tracker leaves the window: about what a jump holds before it commits.
pub(crate) const AFTER_DROP: usize = 24;
/// Above this many phonemes the window commits its older part, keeping the latest `KEEP`.
pub(crate) const MAX_WINDOW: usize = 240;
pub(crate) const KEEP: usize = 120;
/// The window spans one ayah before the anchor and this many after the furthest recited word.
pub(crate) const AHEAD_AYAHS: i64 = 2;
pub(crate) const PHRASE_MAX_COST: f64 = 0.3;
/// Consecutive words a lock off the declared passage spans before it counts as a deliberate jump.
pub(crate) const JUMP_WORDS: i64 = 4;
/// Below this cost per phoneme the lock's words also fit the declared passage: a wrong word that forms another ayah
/// shares most of its words with the passage, a deliberate jump doesn't.
pub(crate) const FITS_PASSAGE: f64 = 0.35;
/// Nats by which the decoded words must beat the written ones over the local window for the error to stand.
pub(crate) const SUPPORT: f64 = 10.0;
/// A wrong word whose changed sounds the decoder heard below this mean confidence must win by twice the margin: on
/// degraded audio a confusable sound (ن for م, ف for ك) is heard at even odds with blank, yet a few of them sum past it.
pub(crate) const UNSURE: f64 = 0.8;
/// Saktah and waqf tokens the listener can emit. A frame gap the pause test labels is the other pause.
pub(crate) const PAUSE_TOKEN: [char; 2] = ['\u{619}', '\u{6dc}'];
/// A dropped consonant-bearing ending takes a consonant plus a long vowel. A brisk murattal phoneme is two frames of
/// the 40 ms stride, and a long vowel is a madd of two counts, so both need 240 ms. A shorter hole between the
/// remaining word and the next onset was not spoken; a longer one can be a phone channel that blanked speech.
pub(crate) const SUFFIX_HOLD_MS: f64 = ((1 + 2) * 2 * 40) as f64;

pub(crate) const OP_START: u8 = 0;
pub(crate) const OP_INS: u8 = 1;
pub(crate) const OP_DIAG: u8 = 2;
pub(crate) const OP_DEL: u8 = 3;
pub(crate) const OP_JUMP: u8 = 4;
pub(crate) const OP_LEAD: u8 = 5;

/// Manner that a held pausal final still separates on a phone band. Nasal hum, liquid (trill or lateral),
/// obstruent (stop or fricative) and glide. ن/م are one nasal; ف/ك are one obstruent, so those channel
/// pairs are not a contradiction. Ghunna marks take the nasal of ن/م; qalqala is not a manner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Manner {
    Nasal,
    Liquid,
    Obstruent,
    Glide,
}

pub(crate) fn manner_of(c: char) -> Option<Manner> {
    Some(match c {
        'ن' | 'م' | 'ں' | '۾' => Manner::Nasal,
        'ر' | 'ل' => Manner::Liquid,
        'و' | 'ي' => Manner::Glide,
        'ء' | 'ب' | 'ت' | 'ث' | 'ج' | 'ح' | 'خ' | 'د' | 'ذ' | 'ز' | 'س' | 'ش' | 'ص' | 'ض' | 'ط' | 'ظ' | 'ع' | 'غ' | 'ف' | 'ق' | 'ك' | 'ه' => {
            Manner::Obstruent
        }
        _ => return None,
    })
}

pub(crate) fn is_cons(c: char) -> bool {
    CONSONANTS.contains(c)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Step {
    Diag { ref_: i64, obs: i64 },
    Del { ref_: i64 },
    Ins { at: i64, obs: i64 },
    Lead { obs: i64 },
    Jump,
}

impl Step {
    /// `"obs" in s`: the step's heard-phoneme index.
    pub(crate) fn obs(&self) -> Option<i64> {
        match *self {
            Step::Diag { obs, .. } | Step::Ins { obs, .. } | Step::Lead { obs } => Some(obs),
            _ => None,
        }
    }
    /// `at` of a diag/del/ins step, as judge reads it (`-1` for the others).
    pub(crate) fn ref_at(&self) -> i64 {
        match *self {
            Step::Diag { ref_, .. } | Step::Del { ref_ } => ref_,
            Step::Ins { at, .. } => at,
            _ => -1,
        }
    }
}

/// An evidence phoneme; `junk` once it is known to be part of a non-Quran phrase.
#[derive(Debug, Clone)]
pub(crate) struct Heard {
    pub p: char,
    pub start: i64,
    pub end: i64,
    pub conf: f64,
    pub junk: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Visit {
    pub word: i64,
    pub covered: i64,
    pub consumed: i64,
    pub cost: f64,
    pub hard: f64,
    /// Consonants heard as themselves.
    pub kept: i64,
    pub obs_from: i64,
    pub obs_to: i64,
    pub step_from: Option<i64>,
    pub step_to: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeardUnion {
    pub obs_from: i64,
    pub obs_to: i64,
    pub observed: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PhraseCandidate {
    pub written: String,
    pub alt: String,
    pub need: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Issue {
    pub cls: MemorizationErrorClass,
    /// Word index of the error; for omissions the first omitted word, with `last` the last one.
    pub word: i64,
    pub last: i64,
    pub obs_from: i64,
    pub obs_to: i64,
    pub observed: Option<String>,
    /// Absorbed speech reported as one word. The original span still owns this accusation's confirmation gates.
    pub heard_union: Option<HeardUnion>,
    /// A lexical candidate's exact neighboring visits; other occurrences must not widen its acoustic window.
    pub support_range: Option<(i64, i64)>,
    /// Score this word's own frames. A short ending disappears when the next word's labels slide onto its tail.
    pub word_local: bool,
    /// Decoded hypothesis over `support_range`: a shorter attested word plus the next written word.
    pub pair: Option<String>,
    /// The joint fit matched the next word, but the main alignment lent its onset to the suffix.
    pub pair_onset: bool,
    /// Attested parallel phrase scored by CTC over `support_range`.
    pub phrase: Option<PhraseCandidate>,
    /// Surplus speech before an ayah's word 1 already spells a whole mushaf word.
    pub lexicon: bool,
    /// A word-final long vowel before a hamza, judged by its duration against this reciter's earlier madd munfasil.
    pub madd: bool,
    /// Substitution taken from the per-word alignment, not a parallel phrase or a lexical candidate.
    pub string_path: bool,
    /// Ayah-final slot before a labelled pause whose last consonant manner contradicts the written pausal final.
    pub manner: bool,
}

impl Issue {
    pub(crate) fn new(cls: MemorizationErrorClass, word: i64, last: i64, obs_from: i64, obs_to: i64) -> Issue {
        Issue {
            cls,
            word,
            last,
            obs_from,
            obs_to,
            observed: None,
            heard_union: None,
            support_range: None,
            word_local: false,
            pair: None,
            pair_onset: false,
            phrase: None,
            lexicon: false,
            madd: false,
            string_path: false,
            manner: false,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Open {
    pub id: String,
    pub issue: Issue,
    pub since_ms: f64,
    /// Occurrence-aware checker: the recitation pass the issue was opened in.
    pub occurrence: Option<u32>,
    /// refinements.omissionDue: the reciter read on past this omission; its `suspected` events carry `due`.
    pub due: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct AyahSpan {
    pub word_from: i64,
    pub word_to: i64,
    pub frame_from: i64,
    pub frame_to: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingGap {
    pub left: i64,
    pub right: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PastMadd {
    pub frame: i64,
    pub span: i64,
}

pub(crate) struct RowCosts {
    pub sub: Vec<f64>,
    pub ins: Vec<f64>,
}

pub(crate) struct SeamCacheEntry {
    pub until: i64,
    /// `(from, to, said)`, relative to the seam's window.
    pub span: Option<(i64, i64, String)>,
}

/// The passage's word range (`passage` upstream: `{ from, to }` as word indices).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Passage {
    pub from: i64,
    pub to: i64,
}

/// What `createChecker` returns upstream (`Checker`): `push`, `end`, `mistakes`, `durations`.
pub struct Checker {
    pub(crate) index: Arc<ReferenceIndex>,
    pub(crate) options_seam_insertion: Option<Box<dyn Fn(&SeamInsertionCandidate) -> bool + Send + Sync>>,
    pub(crate) policy: CheckerPolicy,
    pub(crate) confirm: Confirm,
    pub(crate) omission_due: bool,
    pub(crate) min_confidence: f64,
    pub(crate) token_id: HashMap<char, usize>,
    pub(crate) boundary_token: Option<char>,
    pub(crate) frames: Option<PosteriorFrames>,
    pub(crate) support: f64,
    pub(crate) v2: CheckerV2Options,
    pub(crate) v3: bool,
    pub(crate) heads: HeadFrames,
    pub(crate) gating: GatingConfig,
    pub(crate) windows_cfg: bool,
    pub(crate) snap_frames: i64,
    pub(crate) max_windows: usize,
    pub(crate) flank_anchor: bool,
    pub(crate) occurrences_on: bool,
    pub(crate) durations: Option<DelayedDurations>,
    /// Frames where a heard `|` run started, ascending.
    pub(crate) boundary_frames: Vec<i64>,
    pub(crate) occurrence: u32,
    pub(crate) omission_channel: Channel,
    pub(crate) rank_omission: bool,
    pub(crate) ref_: Arc<[char]>,
    pub(crate) lexical: LexicalWords,
    pub(crate) insertion_evidence: HashMap<String, f64>,
    pub(crate) seam_excision_cache: IndexMap<String, SeamCacheEntry>,
    pub(crate) madd: MaddSites,
    pub(crate) formulas: HashMap<usize, Vec<Vec<char>>>,
    pub(crate) all_spans: Vec<SlotSpan>,
    pub(crate) span_by_id: HashMap<String, usize>,
    /// Spans whose continuation already picked a copy. Their slots are no longer held.
    pub(crate) resolved_spans: HashSet<String>,
    /// Spans the lock has sat in and not yet resolved.
    pub(crate) watching: IndexSet<String>,
    /// Latest locked word. A span that the cursor has left falls back to the copy it is on.
    pub(crate) cursor: i64,
    pub(crate) read_ayah: IndexMap<i64, AyahSpan>,
    pub(crate) locked_ayah: IndexMap<i64, AyahSpan>,
    /// Last ayah the lock finished, or the alignment read through. A flash of the next ayah does not move it.
    pub(crate) settled: i64,
    pub(crate) lock_surah: i64,
    pub(crate) pending_gap: Option<PendingGap>,
    pub(crate) ledger_done: IndexSet<i64>,
    /// Skips the fit already accepted. Re-asserted each window so a later alignment does not resolve them.
    pub(crate) ledger_issues: IndexMap<i64, Issue>,
    /// Ayah span of each accepted ledger skip.
    pub(crate) ledger_spans: IndexMap<i64, i64>,
    /// Obs index where the current push's phonemes start, so a new lock can own that chunk's frames.
    pub(crate) chunk_from: i64,
    /// Held slot accusations whose phones commit already trimmed.
    pub(crate) frozen: IndexMap<i64, (Open, bool)>,
    pub(crate) word_starts: HashSet<i64>,
    pub(crate) ayah_of: Vec<i64>,
    pub(crate) ayah_first: Vec<i64>,
    pub(crate) ayah_last: Vec<i64>,
    pub(crate) phrases: Vec<Vec<char>>,
    pub(crate) latched: bool,
    pub(crate) passage: Option<Passage>,
    pub(crate) frame_ms: f64,
    pub(crate) now_ms: f64,
    pub(crate) tracker_locked: bool,
    /// Aligning against the declared passage; false while following a deliberate jump off it.
    pub(crate) declared: bool,
    /// Phonemes since the last anchor (or the latest `HISTORY` while not anchored).
    pub(crate) obs: Vec<Heard>,
    pub(crate) past_madd: Vec<PastMadd>,
    /// Word the window's alignment starts from; null while not anchored.
    pub(crate) anchor: Option<i64>,
    pub(crate) lead: i64,
    /// The anchor came from a tracker lock rather than a commit, so its first word is an edge.
    pub(crate) from_lock: bool,
    pub(crate) lo: i64,
    pub(crate) hi: i64,
    pub(crate) furthest: i64,
    pub(crate) open: IndexMap<i64, Open>,
    /// Words whose error was confirmed or ended uncertain; never reopened.
    pub(crate) decided: IndexSet<i64>,
    /// Word spans of already-confirmed skipped_passage warnings.
    pub(crate) confirmed_skips: Vec<(i64, i64)>,
    pub(crate) emitted: Vec<CheckerEvent>,
    pub(crate) seq: u64,
    pub(crate) steps: Vec<Step>,
    pub(crate) copy_text: HashSet<i64>,
    pub(crate) cost_lo: i64,
    pub(crate) cost_hi: i64,
    pub(crate) del_cost: Vec<f64>,
    pub(crate) row_costs: HashMap<char, Arc<RowCosts>>,
    pub(crate) pronunciation_cfg: Option<PronunciationConfig>,
    pub(crate) judged_sites: HashSet<String>,
    /// Bumped whenever `obs` is re-cut (`obs = obs.slice(..)` upstream), standing in for `obs === window`.
    pub(crate) obs_gen: u64,
}

fn new_ayah_tables(index: &ReferenceIndex) -> (Vec<i64>, Vec<i64>, Vec<i64>) {
    let mut ayah_of = Vec::new();
    let mut ayah_first: Vec<i64> = Vec::new();
    let mut ayah_last: Vec<i64> = Vec::new();
    for (i, w) in index.words.iter().enumerate() {
        let new_ayah = i == 0 || index.words[i - 1].surah != w.surah || index.words[i - 1].ayah != w.ayah;
        if new_ayah {
            ayah_first.push(i as i64);
            ayah_last.push(i as i64);
        }
        ayah_of.push(ayah_first.len() as i64 - 1);
        let a = ayah_first.len() - 1;
        ayah_last[a] = i as i64;
    }
    (ayah_of, ayah_first, ayah_last)
}

/// Upstream `createChecker(index, options)`.
pub fn create_checker(index: Arc<ReferenceIndex>, options: CheckerOptions) -> Checker {
    let policy = options.policy.unwrap_or_default();
    let confirm = policy.confirm.unwrap_or(Confirm::Delay { ms: 2500.0 });
    let refine = policy.refinements.unwrap_or_default();
    let omission_due = refine.omission_due != Some(false);
    let min_confidence = policy.min_confidence.unwrap_or(0.6);
    let token_id: HashMap<char, usize> = index.tokens.iter().enumerate().map(|(i, &t)| (t, i + 1)).collect();
    // `ref-v3`: `|` is split out of the phonemes and merged into blank wherever identity is scored.
    let boundary_token = index.boundary;
    let boundary_id = boundary_token.and_then(|b| token_id.get(&b).copied());
    let local_window_on = match policy.local_window {
        None => true,
        Some(LocalWindow::On(b)) => b,
        Some(LocalWindow::Nats(_)) => true,
    };
    let frames = if local_window_on { Some(PosteriorFrames::new(index.tokens.len(), boundary_id)) } else { None };
    let support = match policy.local_window {
        Some(LocalWindow::Nats(n)) => n,
        _ => SUPPORT,
    };
    let v2 = options.v2.unwrap_or_default();
    let v3 = boundary_token.is_some();
    let heads = HeadFrames::new(boundary_id);
    let mut gating = v2.gating.clone().unwrap_or_default();
    gating.absence_span_quality = Some(gating.absence_span_quality.unwrap_or(v3));
    let (windows_cfg, snap_frames, max_windows) = match v2.boundary_windows {
        None => (v3, 3, 3),
        Some(BoundaryWindowsOption::On(b)) => (b, 3, 3),
        Some(BoundaryWindowsOption::Config { snap_frames, max_windows }) => (true, snap_frames.unwrap_or(3), max_windows.unwrap_or(3)),
    };
    let flank_anchor = v2.declared_flank_anchor.unwrap_or(v3);
    let occurrences_on = v2.occurrences.unwrap_or(v3);
    let durations_cfg = v2.durations.clone().unwrap_or(DurationsOption::On(v3));
    let has_aux = !index.aux.gem.is_empty();
    let durations = match (&durations_cfg, has_aux) {
        (DurationsOption::On(true), true) => Some(DelayedDurations::new(&DurationConfig::default())),
        (DurationsOption::Config(c), true) => Some(DelayedDurations::new(c)),
        _ => None,
    };
    let omission_channel = channel_from_counts(options.channel.as_ref().unwrap_or(&LISTENER_CHANNEL));
    let rank_omission = !omission_channel.phones.is_empty();
    let ref_ = index.phonemes.clone();
    let lexical = lexical_words(&index);
    let madd = madd_sites(&index);
    let formulas = formula_slots(&index);
    let all_spans: Vec<SlotSpan> = slot_spans(&index).to_vec();
    let mut span_by_id: HashMap<String, usize> = HashMap::new();
    for (i, s) in all_spans.iter().enumerate() {
        span_by_id.insert(span_id(s), i);
    }
    let word_starts: HashSet<i64> = index.words.iter().map(|w| w.start as i64).collect();
    let (ayah_of, ayah_first, ayah_last) = new_ayah_tables(&index);
    let fatiha: Vec<_> = index.words.iter().filter(|w| w.surah == 1 && w.ayah == 1).collect();
    let mut phrases: Vec<Vec<char>> = Vec::new();
    if let Some(pa) = &options.phrases {
        for ph in &pa.phrases {
            let p: Vec<char> = ph.p.chars().collect();
            phrases.push(normalize_phonemes_for_reference(&p, &index));
        }
    }
    phrases.push(ref_[fatiha[0].start..fatiha[fatiha.len() - 1].end].to_vec());
    let latched = options.passage.is_none();
    let word_index_of = |r: &WordRef| index.words.iter().position(|w| w.surah == r.surah && w.ayah == r.ayah && w.word == r.word).map_or(-1, |i| i as i64);
    let passage = options.passage.as_ref().map(|p| Passage { from: word_index_of(&p.from), to: word_index_of(&p.to) });
    let declared = passage.is_some();
    let pronunciation_cfg = if options.mode == Some(CheckerMode::Pronunciation) { Some(options.pronunciation.clone().unwrap_or_default()) } else { None };

    let mut ck = Checker {
        index: index.clone(),
        options_seam_insertion: options.seam_insertion,
        policy,
        confirm,
        omission_due,
        min_confidence,
        token_id,
        boundary_token,
        frames,
        support,
        v2,
        v3,
        heads,
        gating,
        windows_cfg,
        snap_frames,
        max_windows,
        flank_anchor,
        occurrences_on,
        durations,
        boundary_frames: Vec::new(),
        occurrence: 1,
        omission_channel,
        rank_omission,
        ref_,
        lexical,
        insertion_evidence: HashMap::new(),
        seam_excision_cache: IndexMap::new(),
        madd,
        formulas,
        all_spans,
        span_by_id,
        resolved_spans: HashSet::new(),
        watching: IndexSet::new(),
        cursor: -1,
        read_ayah: IndexMap::new(),
        locked_ayah: IndexMap::new(),
        settled: -1,
        lock_surah: -1,
        pending_gap: None,
        ledger_done: IndexSet::new(),
        ledger_issues: IndexMap::new(),
        ledger_spans: IndexMap::new(),
        chunk_from: 0,
        frozen: IndexMap::new(),
        word_starts,
        ayah_of,
        ayah_first,
        ayah_last,
        phrases,
        latched,
        passage,
        frame_ms: 0.0,
        now_ms: 0.0,
        tracker_locked: false,
        declared,
        obs: Vec::new(),
        past_madd: Vec::new(),
        anchor: None,
        lead: 0,
        from_lock: false,
        lo: 0,
        hi: 0,
        furthest: -1,
        open: IndexMap::new(),
        decided: IndexSet::new(),
        confirmed_skips: Vec::new(),
        emitted: Vec::new(),
        seq: 0,
        steps: Vec::new(),
        copy_text: HashSet::new(),
        cost_lo: -1,
        cost_hi: -1,
        del_cost: Vec::new(),
        row_costs: HashMap::new(),
        pronunciation_cfg,
        judged_sites: HashSet::new(),
        obs_gen: 0,
    };
    ck.build_copy_text();
    ck
}

// ---------------------------------------------------------------------------------------------------------------
// Small helpers (upstream's one-line closures)
// ---------------------------------------------------------------------------------------------------------------

/// JS `slice(a, b)` bounds for an array of `len`, including negative indices.
pub(crate) fn js_slice(len: usize, a: i64, b: i64) -> (usize, usize) {
    let len_i = len as i64;
    let rel = |x: i64| if x < 0 { (len_i + x).max(0) } else { x.min(len_i) };
    let (a, b) = (rel(a), rel(b));
    if a >= b { (0, 0) } else { (a as usize, b as usize) }
}

impl Checker {
    pub(crate) fn obs_generation(&self) -> u64 {
        self.obs_gen
    }
    pub(crate) fn parallels(&self) -> &IndexMap<usize, Vec<super::parallel_phrases::ParallelPath>> {
        parallel_paths(&self.index)
    }
    pub(crate) fn nw(&self) -> i64 {
        self.index.words.len() as i64
    }
    pub(crate) fn w_start(&self, wi: i64) -> i64 {
        self.index.words[wi as usize].start as i64
    }
    pub(crate) fn w_end(&self, wi: i64) -> i64 {
        self.index.words[wi as usize].end as i64
    }
    /// `words[wi].end === words[wi].start`.
    pub(crate) fn w_empty(&self, wi: i64) -> bool {
        self.w_start(wi) == self.w_end(wi)
    }
    pub(crate) fn length(&self, wi: i64) -> i64 {
        self.w_end(wi) - self.w_start(wi)
    }
    /// `ref[i]` (`None` where JS reads `undefined`).
    pub(crate) fn rc(&self, i: i64) -> Option<char> {
        if i < 0 { None } else { self.ref_.get(i as usize).copied() }
    }
    pub(crate) fn ref_chars(&self, a: i64, b: i64) -> Vec<char> {
        let (a, b) = js_slice(self.ref_.len(), a, b);
        self.ref_[a..b].to_vec()
    }
    pub(crate) fn ref_str(&self, a: i64, b: i64) -> String {
        self.ref_chars(a, b).into_iter().collect()
    }
    pub(crate) fn word_chars(&self, wi: i64) -> Vec<char> {
        self.ref_chars(self.w_start(wi), self.w_end(wi))
    }
    pub(crate) fn ayah_of(&self, wi: i64) -> i64 {
        if wi < 0 { i64::MIN } else { self.ayah_of.get(wi as usize).copied().unwrap_or(i64::MIN) }
    }
    pub(crate) fn word_at(&self, offset: i64) -> i64 {
        self.index.word_at(offset.max(0) as usize) as i64
    }
    pub(crate) fn to_ref(&self, i: i64) -> WordRef {
        let w = &self.index.words[i as usize];
        WordRef { surah: w.surah, ayah: w.ayah, word: w.word }
    }
    pub(crate) fn token(&self, p: char) -> Option<usize> {
        self.token_id.get(&p).copied()
    }
    /// `[...s].map((p) => tokenId.get(p) ?? 0)`.
    pub(crate) fn ids(&self, s: &[char]) -> Vec<usize> {
        s.iter().map(|p| self.token_id.get(p).copied().unwrap_or(0)).collect()
    }
    pub(crate) fn next_word(&self, wi: i64) -> i64 {
        let mut k = wi + 1;
        while k < self.nw() && self.w_empty(k) {
            k += 1;
        }
        k
    }
    pub(crate) fn prev_word(&self, wi: i64) -> i64 {
        let mut k = wi - 1;
        while k > 0 && self.w_empty(k) {
            k -= 1;
        }
        k
    }
    pub(crate) fn word_index(&self, r: &WordRef) -> i64 {
        self.index.words.iter().position(|w| w.surah == r.surah && w.ayah == r.ayah && w.word == r.word).map_or(-1, |i| i as i64)
    }
    /// `obs.slice(a, b)` as the phoneme string.
    pub(crate) fn heard_str(&self, a: i64, b: i64) -> String {
        let (a, b) = js_slice(self.obs.len(), a, b);
        self.obs[a..b].iter().map(|p| p.p).collect()
    }
    pub(crate) fn heard_chars(&self, a: i64, b: i64) -> Vec<char> {
        let (a, b) = js_slice(self.obs.len(), a, b);
        self.obs[a..b].iter().map(|p| p.p).collect()
    }
    pub(crate) fn off_passage(&self, wi: i64) -> bool {
        match self.passage {
            Some(p) => self.ayah_of(wi) < self.ayah_of(p.from) - 1 || self.ayah_of(wi) > self.ayah_of(p.to) + 1,
            None => false,
        }
    }
    pub(crate) fn gating_on(&self) -> bool {
        self.gating.enabled == Some(GatingEnabled::On) || ((self.gating.enabled.unwrap_or(GatingEnabled::Auto) == GatingEnabled::Auto) && self.heads.has_any())
    }
    pub(crate) fn verify_skips(&self) -> bool {
        self.v2.verify_skips.unwrap_or(self.v3 || self.heads.has_any())
    }
    pub(crate) fn overlaps_confirmed_skip(&self, word: i64, last: i64) -> bool {
        self.confirmed_skips.iter().any(|s| word <= s.1 && s.0 <= last)
    }

    fn insertion_key(word: &WordRef, observed: &str, from: i64, to: i64) -> String {
        serde_json::to_string(&serde_json::json!([word.surah, word.ayah, word.word, observed, from, to])).unwrap()
    }

    /// Ayah-text key: letter identity of an ayah. A refrain copy occurs among its neighbours; a skipped unique ayah
    /// does not.
    pub(crate) fn ayah_text(&self, ayah: i64) -> String {
        let mut s = String::new();
        let mut i = self.ayah_first[ayah as usize];
        while i <= self.ayah_last[ayah as usize] {
            let t = self.index.word_text.get(i as usize).map(|s| s.as_str()).unwrap_or("");
            s.push_str(&letter_skeleton(t));
            s.push('\0');
            i += 1;
        }
        if s.is_empty() {
            self.ref_str(self.w_start(self.ayah_first[ayah as usize]), self.w_end(self.ayah_last[ayah as usize]))
        } else {
            s
        }
    }

    /// Refrain words (an ayah whose letter text occurs again) and the shared words of a near-duplicate span.
    /// The word a span's members disagree on is the slot, not duplicate text.
    fn build_copy_text(&mut self) {
        let mut skel: Vec<String> = Vec::new();
        let mut copies: HashMap<String, i64> = HashMap::new();
        for a in 0..self.ayah_first.len() as i64 {
            let t = self.ayah_text(a);
            *copies.entry(t.clone()).or_insert(0) += 1;
            skel.push(t);
        }
        for a in 0..skel.len() {
            if copies.get(&skel[a]).copied().unwrap_or(0) > 1 {
                let mut w = self.ayah_first[a];
                while w <= self.ayah_last[a] {
                    self.copy_text.insert(w);
                    w += 1;
                }
            }
        }
        for s in &self.all_spans {
            let slot: HashSet<usize> = s.slots.iter().copied().collect();
            for &st in &s.starts {
                for off in 0..s.length {
                    if !slot.contains(&off) {
                        self.copy_text.insert((st + off) as i64);
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Events and decisions
    // -----------------------------------------------------------------------------------------------------------

    pub(crate) fn event(&mut self, o: &Open, state: CheckerState, confidence: Option<f64>) -> CheckerEvent {
        let issue = &o.issue;
        let conf = confidence.unwrap_or_else(|| self.clarity(issue));
        let observed = match &issue.heard_union {
            Some(u) => Some(u.observed.clone()),
            None => issue.observed.clone(),
        };
        let e = CheckerEvent {
            v: EVENT_SCHEMA_VERSION,
            id: o.id.clone(),
            time_ms: self.now_ms,
            state,
            error_class: ErrorClass::from(issue.cls),
            location: self.to_ref(issue.word),
            expected: Some(self.ref_str(self.w_start(issue.word), self.w_end(issue.last))),
            observed,
            confidence: conf,
            occurrence: if self.occurrences_on { Some(o.occurrence.unwrap_or(self.occurrence)) } else { None },
            due: if o.due && state == CheckerState::Suspected { Some(true) } else { None },
        };
        self.emitted.push(e.clone());
        e
    }

    /// Mean decoder confidence over an error's phonemes; for an omission, the phonemes either side of the gap.
    pub(crate) fn clarity(&self, issue: &Issue) -> f64 {
        let len = self.obs.len() as i64;
        let from = js::max(0.0, js::min(issue.obs_from as f64, (len - 1) as f64)) as i64;
        let to = js::min(len as f64, js::max(issue.obs_to as f64, (from + 1) as f64)) as i64;
        let (a, b) = if issue.cls == MemorizationErrorClass::OmittedWord || issue.cls == MemorizationErrorClass::SkippedPassage {
            js_slice(self.obs.len(), (from - 3).max(0), to + 3)
        } else {
            js_slice(self.obs.len(), from, to)
        };
        let span = &self.obs[a..b];
        if span.is_empty() { 0.0 } else { span.iter().fold(0.0, |acc, p| acc + p.conf) / span.len() as f64 }
    }

    pub(crate) fn decide(&mut self, o: &Open, out: &mut Vec<CheckerEvent>, state: Option<CheckerState>) {
        self.open.shift_remove(&o.issue.word);
        self.decided.insert(o.issue.word);
        if o.issue.cls == MemorizationErrorClass::SkippedPassage && self.overlaps_confirmed_skip(o.issue.word, o.issue.last) {
            let e = self.event(o, CheckerState::Resolved, None);
            out.push(e);
            return;
        }
        let final_state = state.unwrap_or_else(|| if self.sure_of(o) { CheckerState::Confirmed } else { CheckerState::Uncertain });
        if o.issue.cls == MemorizationErrorClass::SkippedPassage && final_state == CheckerState::Confirmed {
            self.confirmed_skips.push((o.issue.word, o.issue.last));
        }
        let e = self.event(o, final_state, None);
        out.push(e);
    }

    pub(crate) fn sure_of(&self, o: &Open) -> bool {
        ((self.declared && !self.latched) || self.tracker_locked) && self.heard_sure(&o.issue) && self.supported(&o.issue, false, None) != Some(false) && self.flank_held(&o.issue)
    }

    /// A manner mismatch is sure without the 0.6 cut. The weak-evidence gate still reads the changed phones.
    pub(crate) fn heard_sure(&self, issue: &Issue) -> bool {
        issue.manner || self.clarity(issue) >= self.min_confidence
    }

    /// Every issue open now ends `uncertain` and is never reopened. A real lock loss still does this to all of them.
    pub(crate) fn seal_all(&mut self, out: &mut Vec<CheckerEvent>) {
        let all: Vec<Open> = self.open.values().cloned().collect();
        for o in all {
            self.open.shift_remove(&o.issue.word);
            self.decided.insert(o.issue.word);
            let e = self.event(&o, CheckerState::Uncertain, None);
            out.push(e);
        }
    }

    pub(crate) fn seal_open(&mut self, out: &mut Vec<CheckerEvent>, skip: Option<&HashSet<i64>>) {
        let mut ordered: Vec<Open> = self.open.values().cloned().collect();
        ordered.sort_by(|a, b| a.issue.obs_from.cmp(&b.issue.obs_from));
        let mut keep: HashSet<i64> = HashSet::new();
        for o in &ordered {
            let next = ordered.iter().find(|x| x.issue.obs_from > o.issue.obs_to);
            let to = match next {
                Some(n) => n.issue.obs_from,
                None => self.obs.len() as i64,
            };
            let fit = self.continuation_fit(&o.issue, self.w_end(o.issue.word), to);
            let inserted = if o.issue.cls == MemorizationErrorClass::AddedWord { self.insertion_fit(&o.issue, to) } else { None };
            if fit.is_some_and(|f| f.explains) || inserted.is_some_and(|f| f.explains) {
                keep.insert(o.issue.word);
            }
        }
        let all: Vec<Open> = self.open.values().cloned().collect();
        for o in all {
            if keep.contains(&o.issue.word) || skip.is_some_and(|s| s.contains(&o.issue.word)) {
                continue;
            }
            self.open.shift_remove(&o.issue.word);
            self.decided.insert(o.issue.word);
            let e = self.event(&o, CheckerState::Uncertain, None);
            out.push(e);
        }
    }

    /// Confirm frozen slot accusations, or drop the ones that named the copy the continuation rejected.
    pub(crate) fn release_frozen(&mut self, out: &mut Vec<CheckerEvent>, drop: bool, from: i64, end: f64) {
        let all: Vec<(i64, (Open, bool))> = self.frozen.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (wi, f) in all {
            if wi < from || (wi as f64) >= end {
                continue;
            }
            self.frozen.shift_remove(&wi);
            self.decided.insert(f.0.issue.word);
            let state = if drop {
                CheckerState::Resolved
            } else if f.1 {
                CheckerState::Confirmed
            } else {
                CheckerState::Uncertain
            };
            let e = self.event(&f.0, state, None);
            out.push(e);
        }
    }

    pub(crate) fn freeze_slot(&mut self, wi: i64, o: &Open) {
        if self.frozen.contains_key(&wi) {
            return;
        }
        let sure = self.sure_of(o);
        self.frozen.insert(wi, (o.clone(), sure));
        self.open.shift_remove(&wi);
    }

    // -----------------------------------------------------------------------------------------------------------
    // Slot spans
    // -----------------------------------------------------------------------------------------------------------

    pub(crate) fn note_span(&mut self, wi: i64) {
        if wi < 0 {
            return;
        }
        for s in &self.all_spans {
            let id = span_id(s);
            if self.resolved_spans.contains(&id) || self.watching.contains(&id) {
                continue;
            }
            if s.starts.iter().any(|&st| wi >= st as i64 && wi < (st + s.length) as i64) {
                self.watching.insert(id);
            }
        }
    }

    /// A differing slot of a span the lock is still inside. Accusations there wait for the continuation.
    pub(crate) fn held_slot(&self, wi: i64) -> bool {
        for id in &self.watching {
            if self.resolved_spans.contains(id) {
                continue;
            }
            let Some(&si) = self.span_by_id.get(id) else { continue };
            let s = &self.all_spans[si];
            for &st in &s.starts {
                for &off in &s.slots {
                    if (st + off) as i64 == wi {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(crate) fn slot_words(&self) -> HashSet<i64> {
        let mut out = HashSet::new();
        for id in &self.watching {
            if self.resolved_spans.contains(id) {
                continue;
            }
            let Some(&si) = self.span_by_id.get(id) else { continue };
            let s = &self.all_spans[si];
            for &st in &s.starts {
                for &off in &s.slots {
                    out.insert((st + off) as i64);
                }
            }
        }
        out
    }

    pub(crate) fn resolve_watching(&mut self) {
        for id in self.watching.drain(..) {
            self.resolved_spans.insert(id);
        }
    }

    /// True while the cursor is still inside a watched span or on its first few continuation words.
    pub(crate) fn span_still_open(&self, wi: i64) -> bool {
        for id in &self.watching {
            if self.resolved_spans.contains(id) {
                continue;
            }
            let Some(&si) = self.span_by_id.get(id) else { continue };
            let s = &self.all_spans[si];
            if s.starts.iter().any(|&st| wi >= st as i64 && wi < (st + s.length + 4) as i64) {
                return true;
            }
        }
        false
    }

    // -----------------------------------------------------------------------------------------------------------
    // Public interface
    // -----------------------------------------------------------------------------------------------------------

    /// One evidence chunk and the events the tracker returned for it. Upstream's `push(evidence, events)`.
    pub fn push(&mut self, evidence: &PhonemeEvidence, events: &[EngineEvent]) -> Vec<EngineEvent> {
        self.push_events(evidence, events).into_iter().map(EngineEvent::Checker).collect()
    }

    /// Decides every open error: the session is over, so pending skips are not coming back.
    pub fn end(&mut self, events: &[EngineEvent]) -> Vec<EngineEvent> {
        self.end_events(events).into_iter().map(EngineEvent::Checker).collect()
    }

    /// Confirmed errors, plus resolved ones when the policy counts them.
    pub fn mistakes(&self) -> Vec<CheckerEvent> {
        let count_resolved = self.policy.count_resolved.unwrap_or(false);
        self.emitted.iter().filter(|e| e.state == CheckerState::Confirmed || (count_resolved && e.state == CheckerState::Resolved)).cloned().collect()
    }

    /// Tilawa-v2: duration ratios measured so far (empty unless enabled and the evidence carries `timing`).
    pub fn durations(&self) -> &[DurationRatio] {
        match &self.durations {
            Some(d) => d.all(),
            None => &[],
        }
    }

    fn push_events(&mut self, evidence: &PhonemeEvidence, events: &[EngineEvent]) -> Vec<CheckerEvent> {
        let (evidence, boundaries) = split_boundaries(evidence, self.boundary_token);
        if self.boundary_token.is_some() && !boundaries.is_empty() {
            self.boundary_frames.extend(boundaries);
            let n = self.boundary_frames.len();
            if n > 512 {
                self.boundary_frames.drain(0..n - 512);
            }
        }
        if let Some(h) = &evidence.heads {
            let _ = self.heads.append(h);
        }
        for p in &evidence.phonemes {
            for m in p.seam_insertions.iter().flatten() {
                if m.marginal.is_finite() && m.marginal >= 0.0 && m.marginal <= 1.0 && m.to_frame > m.from_frame {
                    let key = Self::insertion_key(&m.word, &m.observed, m.from_frame, m.to_frame);
                    let prev = self.insertion_evidence.get(&key).copied().unwrap_or(0.0);
                    self.insertion_evidence.insert(key, js::max(prev, m.marginal));
                }
            }
        }
        let mut out: Vec<CheckerEvent> = Vec::new();
        self.frame_ms = evidence.frame_ms;
        if let (Some(frames), Some(post)) = (self.frames.as_mut(), &evidence.posteriors) {
            let _ = frames.append(post);
        }
        let next = self.track(events, &mut out);
        let before = self.obs.len();
        for p in &evidence.phonemes {
            self.obs.push(Heard { p: p.p.chars().next().unwrap_or('\0'), start: p.start, end: p.end, conf: p.conf, junk: false });
        }
        self.chunk_from = before as i64;
        self.mark_phrases(before as i64);
        if let Some(last) = self.obs.last() {
            self.now_ms = js::max(self.now_ms, (last.end + 1) as f64 * self.frame_ms);
        }
        self.anchor_on(next, events);
        if self.anchor.is_none() {
            if self.obs.len() > HISTORY {
                let n = self.obs.len();
                self.obs.drain(0..n - HISTORY);
                self.obs_gen += 1;
            }
        } else {
            let window = self.obs_generation();
            self.evaluate(&mut out, false);
            let measured = self.measure_durations();
            // A commit re-cuts `obs` under the alignment's indices; the next push realigns.
            if self.pronunciation_cfg.is_some() && window == self.obs_generation() {
                self.judge_pronunciation(&mut out, &measured, false);
            }
        }
        if self.frames.is_some() && !self.obs.is_empty() {
            let floor = self.ledger_floor();
            let first = self.obs[0].start;
            let to = match floor {
                None => first,
                Some(f) => first.min(f),
            };
            if let Some(fr) = self.frames.as_mut() {
                fr.drop_before(to);
            }
            if self.heads.has_any() {
                self.heads.drop_before(to);
            }
        }
        out
    }

    fn end_events(&mut self, events: &[EngineEvent]) -> Vec<CheckerEvent> {
        let mut out: Vec<CheckerEvent> = Vec::new();
        let next = self.track(events, &mut out);
        self.anchor_on(next, events);
        let window = self.obs_generation();
        self.evaluate(&mut out, true);
        if self.pronunciation_cfg.is_some() && self.anchor.is_some() && !self.obs.is_empty() && window == self.obs_generation() {
            self.judge_pronunciation(&mut out, &[], true);
        }
        out
    }
}
