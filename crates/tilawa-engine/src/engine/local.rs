//! Upstream `src/engine/local.ts`: the tracker's streaming local search around a bookmark.
//!
//! Upstream's `createLocalSearch` builds per-ayah tables from the index on every call; here they are a [`LocalIndex`]
//! that can be built once and shared (`create_local_search_with`), the values are the same. The search state is held in
//! `Arc`s that a step replaces rather than writes into, so `save` shares them (as upstream's comment says).

// Upstream's statement shapes are kept, so the port can be diffed against the next release.
#![allow(clippy::needless_range_loop)]

use std::collections::HashSet;
use std::sync::Arc;

use super::fuzzy::{deletion_cost, insertion_cost, is_consonant, sub_cost, UNIT};
use super::reference::ReferenceIndex;

/// Jumping to another word start: back for a repeat or self-correction, ahead for a skip. Both cost the same, so where
/// a landing word's opening also occurs earlier in the window the audio decides, not the direction.
const JUMP_COST: f64 = 2.0 * UNIT;
/// Per phoneme of jump distance; small enough to only break ties, in favour of the nearer landing.
const JUMP_DISTANCE: f64 = 1e-3;
/// The window spans this many ayahs before and after the bookmark's ayah.
const BACK_AYAHS: usize = 2;
const AHEAD_AYAHS: usize = 2;
/// Entering the next surah: reciters say a basmala between surahs, which the tracker hands to global search, so what
/// reaches a surah's end here (a takbir, a new passage) shouldn't slide into the next surah's opening.
const SURAH_ENTRY: f64 = 3.0 * UNIT;
/// Recent cost is averaged over this many observed phonemes.
const RECENT: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalPosition {
    /// Reference phonemes consumed up to here (exclusive end of the last matched phoneme).
    pub offset: usize,
    /// Where the current contiguous run began; resets on a jump.
    pub origin: usize,
    /// Unweighted edits along the run, for its PER.
    pub edits: usize,
    /// Weighted cost per observed phoneme over the last `RECENT` phonemes, in plain edits.
    pub recent_cost: f64,
    /// Weighted cost of the last observed phoneme, in plain edits.
    pub step_cost: f64,
    /// Phonemes of the current word (the one holding `offset - 1`) heard exactly as written along the best path, counted
    /// from that word's start; 0 at a word the run entered by a jump arc's deletion or has not matched yet.
    pub word_matches: usize,
    /// The current word's consonants heard exactly as written along the best path, a doubled consonant (a shadda: a sun
    /// letter, idgham) once; 0 at a word not matched yet. Counted only with `count_consonants`.
    pub consonant_matches: usize,
    /// Phonemes of the word before the current one heard exactly as written along the best path; 0 when the path entered
    /// the current word by a jump arc, or left the word before out whole. Counted only with `count_consonants` (and
    /// `count_matches`).
    pub previous_matches: usize,
}

/// `Omit<LocalPosition, "recentCost" | ...> & { wordMatches?, consonantMatches? }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalStart {
    pub offset: usize,
    pub origin: usize,
    pub edits: usize,
    pub word_matches: Option<usize>,
    pub consonant_matches: Option<usize>,
}

/// refinements.passageWindow: the declared passage, as the phonemes from its first word's start to its last word's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalPassage {
    pub from: usize,
    pub to: usize,
}

/// What the search counts beyond its position, and where a declared passage bounds it.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalSearchOptions {
    /// `Some(false)` leaves `word_matches` at 0 and skips counting it (the tracker reads it for `consonantConfirm` and
    /// `rivalHold`).
    pub count_matches: Option<bool>,
    /// Count `consonant_matches` and `previous_matches` (the tracker reads them only for `consonantConfirm` and
    /// `rivalHold`).
    pub count_consonants: Option<bool>,
    /// refinements.passageWindow: while the search's position is inside it, no jump arc lands past its end: the search
    /// leaves the passage forward only by reading on, in order, from its last word. Its window, its steps, a jump back
    /// (before the passage's start too) and a search whose position is past the end, where the reciter read on, are as
    /// without it.
    pub passage: Option<LocalPassage>,
    /// refinements.restartNoEntry: a jump arc back to the first word of the surah the search is in costs a plain jump: a
    /// restart, not an entry into the surah, which pays `SURAH_ENTRY`.
    pub restart_no_entry: Option<bool>,
}

/// The per-index tables a search reads: its ayahs, word starts and surah openings.
#[derive(Debug)]
pub struct LocalIndex {
    ayah_of_word: Vec<usize>,
    ayah_start: Vec<usize>,
    ayah_end: Vec<usize>,
    word_starts: HashSet<usize>,
    surah_first: HashSet<usize>,
}

impl LocalIndex {
    pub fn new(index: &ReferenceIndex) -> LocalIndex {
        let mut ayah_of_word: Vec<usize> = Vec::new();
        let mut ayah_start: Vec<usize> = Vec::new();
        let mut ayah_end: Vec<usize> = Vec::new();
        for (i, w) in index.words.iter().enumerate() {
            let prev = if i > 0 { index.words.get(i - 1) } else { None };
            if prev.is_none_or(|p| p.surah != w.surah || p.ayah != w.ayah) {
                ayah_start.push(w.start);
                ayah_end.push(0);
            }
            ayah_of_word.push(ayah_start.len() - 1);
            let last = ayah_start.len() - 1;
            ayah_end[last] = w.end;
        }
        let word_starts: HashSet<usize> = index.words.iter().map(|w| w.start).collect();
        // At-Tawba is the one surah entered without a basmala.
        let surah_first: HashSet<usize> =
            index.words.iter().enumerate().filter(|&(i, w)| i > 0 && w.surah != index.words[i - 1].surah && w.surah != 9).map(|(_, w)| w.start).collect();
        LocalIndex { ayah_of_word, ayah_start, ayah_end, word_starts, surah_first }
    }
}

/// The search state, to rewind to with `restore`.
#[derive(Debug, Clone)]
pub struct LocalSaved {
    lo: usize,
    cost: Arc<Vec<f64>>,
    origin: Arc<Vec<i32>>,
    edits: Arc<Vec<i32>>,
    matches: Arc<Vec<i32>>,
    consonant_hits: Arc<Vec<i32>>,
    previous: Arc<Vec<i32>>,
    best: usize,
    ayah: i64,
    recent: Vec<f64>,
}

/// Streaming alignment around a bookmark: one DP column over a window of nearby ayahs, advanced one observed phoneme at
/// a time, with jump arcs from the best state to any word start in the window. Work per phoneme is bounded by the window.
#[derive(Debug)]
pub struct LocalSearch {
    index: Arc<ReferenceIndex>,
    tables: Arc<LocalIndex>,
    counting: bool,
    consonants: bool,
    passage: Option<LocalPassage>,
    restart_no_entry: bool,
    s: LocalSaved,
}

pub fn create_local_search(index: Arc<ReferenceIndex>, start: LocalStart, options: LocalSearchOptions) -> LocalSearch {
    let tables = Arc::new(LocalIndex::new(&index));
    create_local_search_with(index, tables, start, options)
}

pub fn create_local_search_with(index: Arc<ReferenceIndex>, tables: Arc<LocalIndex>, start: LocalStart, options: LocalSearchOptions) -> LocalSearch {
    let counting = options.count_matches != Some(false);
    let consonants = options.count_consonants == Some(true) && counting;
    let s = LocalSaved {
        lo: 0,
        cost: Arc::new(Vec::new()),
        origin: Arc::new(Vec::new()),
        edits: Arc::new(Vec::new()),
        matches: Arc::new(Vec::new()),
        consonant_hits: Arc::new(Vec::new()),
        previous: Arc::new(Vec::new()),
        best: start.offset,
        ayah: -1,
        recent: Vec::new(),
    };
    let mut me = LocalSearch { index, tables, counting, consonants, passage: options.passage, restart_no_entry: options.restart_no_entry == Some(true), s };
    me.recentre(start.offset);
    let at = start.offset - me.s.lo;
    Arc::make_mut(&mut me.s.cost)[at] = 0.0;
    Arc::make_mut(&mut me.s.origin)[at] = start.origin as i32;
    Arc::make_mut(&mut me.s.edits)[at] = start.edits as i32;
    if me.counting {
        Arc::make_mut(&mut me.s.matches)[at] = start.word_matches.unwrap_or(0) as i32;
    }
    if me.consonants {
        Arc::make_mut(&mut me.s.consonant_hits)[at] = start.consonant_matches.unwrap_or(0) as i32;
    }
    me
}

impl LocalSearch {
    fn surah_of(&self, offset: usize) -> u32 {
        self.index.words[self.index.word_at(offset)].surah
    }

    fn entry(&self, offset: usize) -> f64 {
        if self.tables.surah_first.contains(&offset) { SURAH_ENTRY } else { 0.0 }
    }

    fn crossing(&self, offset: usize) -> f64 {
        if self.surah_of(offset) == self.surah_of(self.s.best.saturating_sub(1)) { 0.0 } else { SURAH_ENTRY }
    }

    fn ayah_of(&self, offset: usize) -> usize {
        self.tables.ayah_of_word[self.index.word_at(offset.saturating_sub(1))]
    }

    fn recentre(&mut self, offset: usize) {
        let a = self.ayah_of(offset) as i64;
        if a == self.s.ayah {
            return;
        }
        self.s.ayah = a;
        let a = a as usize;
        let t = &self.tables;
        let new_lo = t.ayah_start[a.saturating_sub(BACK_AYAHS)];
        let new_hi = t.ayah_end[(a + AHEAD_AYAHS).min(t.ayah_end.len() - 1)];
        let len = new_hi - new_lo + 1;
        let mut c = vec![f64::INFINITY; len];
        let mut o = vec![0i32; len];
        let mut e = vec![0i32; len];
        let mut m = vec![0i32; if self.counting { len } else { 0 }];
        let mut q = vec![0i32; if self.consonants { len } else { 0 }];
        let mut r = vec![0i32; if self.consonants { len } else { 0 }];
        let s = &self.s;
        for i in 0..len {
            let old = (new_lo + i) as i64 - s.lo as i64;
            if old >= 0 && (old as usize) < s.cost.len() {
                let old = old as usize;
                c[i] = s.cost[old];
                o[i] = s.origin[old];
                e[i] = s.edits[old];
                if self.counting {
                    m[i] = s.matches[old];
                }
                if self.consonants {
                    q[i] = s.consonant_hits[old];
                    r[i] = s.previous[old];
                }
            }
        }
        let s = &mut self.s;
        s.lo = new_lo;
        s.cost = Arc::new(c);
        s.origin = Arc::new(o);
        s.edits = Arc::new(e);
        s.matches = Arc::new(m);
        s.consonant_hits = Arc::new(q);
        s.previous = Arc::new(r);
    }

    /// Consume one observed phoneme.
    pub fn step(&mut self, p: char) {
        let index = Arc::clone(&self.index);
        let tables = Arc::clone(&self.tables);
        let (counting, consonants) = (self.counting, self.consonants);
        let refp: &[char] = &index.phonemes;
        let lo = self.s.lo;
        let best = self.s.best;
        let n = self.s.cost.len();
        let base = self.s.cost[best - lo];
        // refinements.passageWindow: from inside the declared passage, no jump lands past its end.
        let jumps_to = match self.passage {
            Some(ps) if best >= ps.from && best <= ps.to => ps.to as f64,
            _ => f64::INFINITY,
        };
        let mut c = vec![0.0f64; n];
        let mut o = vec![0i32; n];
        let mut e = vec![0i32; n];
        let mut m = vec![0i32; if counting { n } else { 0 }];
        let mut q = vec![0i32; if consonants { n } else { 0 }];
        let mut r = vec![0i32; if consonants { n } else { 0 }];
        let s = &self.s;
        for i in 0..n {
            let at = lo + i;
            let mut bc = s.cost[i] + insertion_cost(refp, at, p, None);
            let mut bo = s.origin[i];
            let mut be = s.edits[i] + 1;
            let mut bm = if counting { s.matches[i] } else { 0 };
            let mut bq = if consonants { s.consonant_hits[i] } else { 0 };
            let mut br = if consonants { s.previous[i] } else { 0 };
            if i > 0 {
                let sc = sub_cost(refp[at - 1], p) + self.entry(at - 1);
                let edit: i32 = if refp[at - 1] == p { 0 } else { 1 };
                // Consuming a word's first phoneme starts counting that word's matches afresh.
                let opens = tables.word_starts.contains(&(at - 1));
                // A consonant heard as written counts once however long it is held: a doubled one is one consonant.
                let hit: i32 = if consonants && edit == 0 && is_consonant(p) && (opens || !(at >= 2 && refp[at - 2] == p)) { 1 } else { 0 };
                // On a tie, consuming the reference beats an insertion, so a correct recitation keeps advancing.
                if s.cost[i - 1] + sc <= bc {
                    bc = s.cost[i - 1] + sc;
                    bo = s.origin[i - 1];
                    be = s.edits[i - 1] + edit;
                    if counting {
                        bm = (if opens { 0 } else { s.matches[i - 1] }) + 1 - edit;
                    }
                    if consonants {
                        bq = (if opens { 0 } else { s.consonant_hits[i - 1] }) + hit;
                        br = if opens { s.matches[i - 1] } else { s.previous[i - 1] };
                    }
                }
                let from = at - 1;
                if from != best && (from as f64) < jumps_to && tables.word_starts.contains(&from) {
                    // refinements.restartNoEntry: back to the first word of the surah the search is in is a restart, no entry.
                    let enter = if self.entry(at - 1) != 0.0 && !(self.restart_no_entry && self.crossing(from) == 0.0) { self.entry(at - 1) } else { 0.0 };
                    let dist = (from as i64 - best as i64).abs() as f64;
                    let j = base + JUMP_COST + dist * JUMP_DISTANCE + sc - self.entry(at - 1) + enter
                        + (if self.entry(at - 1) != 0.0 { 0.0 } else { self.crossing(from) });
                    if j < bc {
                        bc = j;
                        bo = from as i32;
                        be = edit;
                        bm = 1 - edit;
                        bq = hit;
                        br = 0;
                    }
                }
                let d = c[i - 1] + deletion_cost(refp, at - 1) + self.entry(at - 1);
                if d < bc {
                    bc = d;
                    bo = o[i - 1];
                    be = e[i - 1] + 1;
                    if counting {
                        bm = if opens { 0 } else { m[i - 1] };
                    }
                    if consonants {
                        bq = if opens { 0 } else { q[i - 1] };
                        br = if opens { m[i - 1] } else { r[i - 1] };
                    }
                }
            }
            c[i] = bc;
            o[i] = bo;
            e[i] = be;
            if counting {
                m[i] = bm;
            }
            if consonants {
                q[i] = bq;
                r[i] = br;
            }
        }

        // Lowest cost wins; ties go to the state nearest plain forward progress.
        let mut k: Option<usize> = None;
        let dist = |i: usize| (lo as i64 + i as i64 - best as i64 - 1).abs();
        for i in 0..n {
            match k {
                None => k = Some(i),
                Some(kk) => {
                    if c[i] < c[kk] || (c[i] == c[kk] && dist(i) < dist(kk)) {
                        k = Some(i);
                    }
                }
            }
        }
        let k = k.expect("a window has states");
        let min = c[k];
        for v in c.iter_mut() {
            *v -= min;
        }
        let s = &mut self.s;
        s.recent.push(min - base);
        if s.recent.len() > RECENT {
            s.recent.remove(0);
        }
        s.cost = Arc::new(c);
        s.origin = Arc::new(o);
        s.edits = Arc::new(e);
        s.matches = Arc::new(m);
        s.consonant_hits = Arc::new(q);
        s.previous = Arc::new(r);
        s.best = lo + k;
        let best = s.best;
        self.recentre(best);
    }

    pub fn position(&self) -> LocalPosition {
        let s = &self.s;
        let i = s.best - s.lo;
        let recent_cost = if s.recent.is_empty() {
            0.0
        } else {
            s.recent.iter().fold(0.0, |a, b| a + b) / UNIT / s.recent.len() as f64
        };
        LocalPosition {
            offset: s.best,
            origin: s.origin[i] as usize,
            edits: s.edits[i] as usize,
            recent_cost,
            step_cost: s.recent.last().copied().unwrap_or(0.0) / UNIT,
            word_matches: if self.counting { s.matches[i] as usize } else { 0 },
            consonant_matches: if self.consonants { s.consonant_hits[i] as usize } else { 0 },
            previous_matches: if self.consonants { s.previous[i] as usize } else { 0 },
        }
    }

    /// The search state, to rewind to with `restore`. Steps replace the arrays rather than writing into them, so a saved
    /// state shares them.
    pub fn save(&self) -> LocalSaved {
        self.s.clone()
    }

    pub fn restore(&mut self, state: &LocalSaved) {
        self.s = state.clone();
    }
}
