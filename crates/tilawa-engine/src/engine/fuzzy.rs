//! Upstream `src/engine/fuzzy.ts`: weighted phoneme edit costs and the fuzzy alignments the tracker and checker use.
//!
//! Phoneme strings are `&[char]` (see `align`). Costs are `f64`, as in JS; they are whole numbers of `UNIT` plus
//! multiples of `EDIT` (2^-20), all exact in f64, so results match upstream to the last bit. The multi-letter madd
//! spellings of upstream's `MADD_LETTERS` (`aa`, `ii`, `uu`, from the v1/v2 inventories) cannot occur in a `char`
//! sequence and are left out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::align::AlignmentOp;
use crate::js;

/// Integer cost units; one plain edit costs `UNIT`.
pub const UNIT: f64 = 10.0;
const LENGTH_CHANGE: f64 = 2.0;
const CONFUSABLE: f64 = 5.0;
const SHORT_VOWEL: f64 = 5.0;

const MADD_LETTERS: [char; 6] = ['ا', 'ۦ', 'ۥ', 'A', 'I', 'U'];
const SHORT_VOWELS: [char; 6] = ['َ', 'ُ', 'ِ', 'a', 'i', 'u'];
const WORD_BOUNDARY: char = '|';
const CONFUSABLE_PAIRS: [(char, char); 8] = [('ه', 'ح'), ('ع', 'ء'), ('ص', 'س'), ('ض', 'د'), ('ط', 'ت'), ('ق', 'ك'), ('ذ', 'ز'), ('ث', 'س')];
/// The plain consonants: no vowel, madd, ghunna or qalqalah mark.
pub const CONSONANTS: &str = "ءبتثجحخدذرزسشصضطظعغفقكلمنهوي";

/// Whether `c` is one of the plain [`CONSONANTS`] (upstream `CONSONANTS.has(c)`).
pub fn is_consonant(c: char) -> bool {
    CONSONANTS.contains(c)
}

fn confusable(ref_: char, obs: char) -> bool {
    CONFUSABLE_PAIRS.iter().any(|&(a, b)| (a == ref_ && b == obs) || (b == ref_ && a == obs))
}

fn is_madd_letter(p: char) -> bool {
    MADD_LETTERS.contains(&p)
}

fn is_short_vowel(p: char) -> bool {
    SHORT_VOWELS.contains(&p)
}

pub fn sub_cost(ref_: char, obs: char) -> f64 {
    if ref_ == obs {
        return 0.0;
    }
    if confusable(ref_, obs) {
        return CONFUSABLE;
    }
    if is_short_vowel(ref_) && is_short_vowel(obs) {
        return SHORT_VOWEL;
    }
    UNIT
}

/// Ghunna is written as a run: `ں` for ikhfaa, `۾` for ikhfaa shafawi, `نننن`/`مممم` for a mushaddad noon or meem.
const GHUNNA_RUNS: [char; 2] = ['ں', '۾'];
const GHUNNA_DOUBLED: [char; 2] = ['ن', 'م'];

/// Whether a run of `p` that is `run` long before an edit and `run ± 1` after it is still the same sound, held
/// longer or shorter. A doubled noon or meem shorter than 3 is a shadda, so shortening it is a real error.
fn is_lengthening(p: char, run: f64) -> bool {
    if is_madd_letter(p) || GHUNNA_RUNS.contains(&p) {
        return run >= 2.0;
    }
    if GHUNNA_DOUBLED.contains(&p) {
        return run >= 3.0;
    }
    false
}

/// Sounds whose held length varies between reciters; runs of them collapse before posterior scoring.
pub fn is_held(p: char) -> bool {
    is_madd_letter(p) || GHUNNA_RUNS.contains(&p)
}

/// Collapse held-sound runs so CTC scoring doesn't charge length: a madd or ghunna run becomes one token, and a noon or
/// meem run of 3 or more (ghunna on a shadda) becomes two. Length stays the decoded alignment's job.
pub fn collapse_held(tokens: &[char]) -> Vec<char> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let mut j = i;
        while j < tokens.len() && tokens[j] == tokens[i] {
            j += 1;
        }
        let run = j - i;
        let keep = if is_held(tokens[i]) {
            1
        } else if GHUNNA_DOUBLED.contains(&tokens[i]) && run >= 3 {
            2
        } else {
            run
        };
        for _ in 0..keep {
            out.push(tokens[i]);
        }
        i = j;
    }
    out
}

fn indel_cost(p: char, lengthening: bool) -> f64 {
    if lengthening {
        return LENGTH_CHANGE;
    }
    if p == WORD_BOUNDARY {
        return LENGTH_CHANGE;
    }
    if is_short_vowel(p) {
        return SHORT_VOWEL;
    }
    UNIT
}

/// Length of the run of `s[k]` that contains `k`.
fn run_at(s: &[char], k: usize) -> usize {
    let mut a = k;
    let mut b = k;
    while a > 0 && s[a - 1] == s[k] {
        a -= 1;
    }
    while b + 1 < s.len() && s[b + 1] == s[k] {
        b += 1;
    }
    b - a + 1
}

/// Inserting `p` before `ref_[at]`: lengthening when it sits beside a reference run of `p`. Only `ref_` before `end`
/// counts as a neighbour; `end: None` is upstream's default, `ref_.len()`.
pub fn insertion_cost(ref_: &[char], at: usize, p: char, end: Option<usize>) -> f64 {
    let end = end.unwrap_or(ref_.len());
    let before = if at > 0 && ref_.get(at - 1) == Some(&p) { run_at(ref_, at - 1) } else { 0 };
    let after = if at < end && ref_.get(at) == Some(&p) { run_at(ref_, at) } else { 0 };
    indel_cost(p, is_lengthening(p, (before.max(after) + 1) as f64))
}

/// Dropping `ref_[at]`: shortening when it's part of a held run.
pub fn deletion_cost(ref_: &[char], at: usize) -> f64 {
    indel_cost(ref_[at], is_lengthening(ref_[at], run_at(ref_, at) as f64))
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpanAlignment {
    /// Half-open phoneme range in the searched reference.
    pub start: usize,
    pub end: usize,
    /// Weighted cost in `UNIT`s, for ranking only.
    pub cost: f64,
    /// Unweighted phoneme edits along `path` divided by the matched reference length.
    pub per: f64,
    /// `refAt` is relative to `start`.
    pub path: Vec<AlignmentOp>,
}

const INF: f64 = f64::INFINITY;

/// What upstream keeps in module-level `codes` / `subRows`: a token code per phoneme seen and, per written phoneme, the
/// substitution cost row by observed token code. A cache only; the numbers are `subCost` plus `EDIT`.
#[derive(Default)]
struct SubTables {
    codes: HashMap<char, usize>,
    tokens: Vec<char>,
    rows: Vec<Option<(usize, Rc<Vec<f64>>)>>,
}

thread_local! {
    static SUB_TABLES: RefCell<SubTables> = RefCell::new(SubTables::default());
}

fn token_code(p: char) -> usize {
    SUB_TABLES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(&c) = t.codes.get(&p) {
            return c;
        }
        let c = t.tokens.len();
        t.codes.insert(p, c);
        t.tokens.push(p);
        c
    })
}

/// `subCost(ref, obs) + EDIT` by observed token code, or 0 on a match; rows grow as new tokens appear.
fn sub_table(ref_code: usize) -> Rc<Vec<f64>> {
    SUB_TABLES.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(Some((filled, row))) = t.rows.get(ref_code) {
            if *filled == t.tokens.len() {
                return row.clone();
            }
        }
        let ref_ = t.tokens[ref_code];
        let row: Vec<f64> = t.tokens.iter().map(|&obs| if ref_ == obs { 0.0 } else { sub_cost(ref_, obs) + EDIT }).collect();
        let row = Rc::new(row);
        let filled = t.tokens.len();
        if t.rows.len() <= ref_code {
            t.rows.resize(ref_code + 1, None);
        }
        t.rows[ref_code] = Some((filled, row.clone()));
        row
    })
}

/// Each plain edit adds this to the DP key, so equal weighted costs resolve to the path with fewer edits and the PER
/// isn't inflated by an arbitrary choice. A power of two keeps the sums exact; it stays below 1 for up to 2^20 edits.
const EDIT: f64 = 1.0 / 1_048_576.0;
/// Starting inside a word: the clip was cut mid-word.
pub const MID_WORD_START: f64 = 10.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct AlignOptions<'a> {
    /// Per-phoneme decoder confidence. Leading observed phonemes can be dropped at `UNIT * conf` each.
    pub conf: Option<&'a [f64]>,
    /// Only allow starts where this holds. Other starts cost `MID_WORD_START`.
    pub strict_start: bool,
}

/// The cost `align_substring(ref, lo, hi, obs, |o| o == lo, strict_start)` finds for `obs`, kept as `obs` grows a
/// phoneme at a time: one DP column per phoneme instead of the whole table per call. `cost()` is `None` where that
/// alignment is `None`.
///
/// Upstream's `growingFit` closure is a struct; it owns an `Arc` of the reference (`ReferenceIndex::phonemes`).
#[derive(Debug, Clone)]
pub struct GrowingFit {
    ref_: Arc<[char]>,
    lo: usize,
    hi: usize,
    n: usize,
    del: Vec<f64>,
    col: Vec<f64>,
    cost: f64,
    heard: usize,
}

pub fn growing_fit(ref_: Arc<[char]>, lo: usize, hi: usize) -> GrowingFit {
    let n = hi - lo;
    let mut del = vec![0.0; n + 1];
    for i in 1..=n {
        del[i] = deletion_cost(&ref_, lo + i - 1) + EDIT;
    }
    let mut col = vec![INF; n + 1];
    col[0] = 0.0;
    GrowingFit { ref_, lo, hi, n, del, col, cost: 0.0, heard: 0 }
}

impl GrowingFit {
    /// Phonemes pushed so far.
    pub fn heard(&self) -> usize {
        self.heard
    }

    pub fn push(&mut self, p: char) {
        let (ref_, lo, hi, n) = (&self.ref_, self.lo, self.hi, self.n);
        let col = &self.col;
        let mut next = vec![0.0f64; n + 1];
        next[0] = col[0] + (insertion_cost(ref_, lo, p, Some(hi)) + EDIT);
        let mut min = next[0];
        for i in 1..=n {
            let r = ref_[lo + i - 1];
            let mut v = col[i] + (insertion_cost(ref_, lo + i, p, Some(hi)) + EDIT);
            let sub = col[i - 1] + if r == p { 0.0 } else { sub_cost(r, p) + EDIT };
            if sub < v {
                v = sub;
            }
            let gap = next[i - 1] + self.del[i];
            if gap < v {
                v = gap;
            }
            next[i] = v;
            if v < min {
                min = v;
            }
        }
        self.col = next;
        self.cost = min;
        self.heard += 1;
    }

    /// As `align_substring` reports it: the weighted cost, without the edit count that only breaks ties.
    pub fn cost(&self) -> Option<f64> {
        if self.cost < INF { Some(self.cost.floor()) } else { None }
    }
}

/// The least that inserting or dropping `p` costs anywhere: a held sound's lengthening, where `p` can be one.
fn indel_floor(p: char) -> f64 {
    indel_cost(p, is_lengthening(p, INF))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitBound {
    pub start: usize,
    pub bound: f64,
}

struct FitWalk<'a> {
    ref_: &'a [char],
    starts: &'a [usize],
    end: &'a dyn Fn(usize) -> usize,
    obs: &'a [char],
    bar: f64,
    m: usize,
    floor: Vec<f64>,
    plain: Vec<f64>,
    subs: HashMap<char, Rc<Vec<f64>>>,
    rows: Vec<Vec<f64>>,
    found: Vec<FitBound>,
}

impl FitWalk<'_> {
    /// Per reference phoneme, what substituting it for each heard phoneme costs.
    fn sub_row(&mut self, r: char) -> Rc<Vec<f64>> {
        if let Some(row) = self.subs.get(&r) {
            return row.clone();
        }
        let row: Rc<Vec<f64>> = Rc::new((0..self.m).map(|j| sub_cost(r, self.obs[j])).collect());
        self.subs.insert(r, row.clone());
        row
    }

    /// Starts [a, b) share their first `depth` phonemes, which `rows[depth]` aligns against each prefix of `obs`; `best`
    /// is the cheapest fit of all of `obs` to some prefix of them (a fit's reference end is free).
    fn walk(&mut self, a: usize, b: usize, depth: usize, best: f64) {
        if best < self.bar {
            for k in a..b {
                self.found.push(FitBound { start: self.starts[k], bound: best });
            }
            return;
        }
        let m = self.m;
        while self.rows.len() <= depth + 1 {
            self.rows.push(vec![0.0; m + 1]);
        }
        let mut k = a;
        while k < b {
            let s = self.starts[k];
            let e = (self.end)(s);
            if s + depth >= e {
                k += 1;
                continue;
            }
            let r = self.ref_[s + depth];
            let mut l = k + 1;
            while l < b && self.starts[l] + depth < (self.end)(self.starts[l]) && self.ref_[self.starts[l] + depth] == r {
                l += 1;
            }
            let one = l - k == 1;
            let del = if one { deletion_cost(self.ref_, s + depth) } else { indel_floor(r) };
            let sub = self.sub_row(r);
            // With one start, an insertion beside a run of its sound (before or after it) is priced as `insertionCost` does.
            let at = s + depth + 1;
            let before = self.ref_.get(at - 1).copied();
            let after = if at < e { self.ref_.get(at).copied() } else { None };
            let ref_ = self.ref_;
            let obs = self.obs;
            let (lo_rows, hi_rows) = self.rows.split_at_mut(depth + 1);
            let row = &lo_rows[depth];
            let next = &mut hi_rows[0];
            next[0] = row[0] + del;
            let mut min = next[0];
            for j in 1..=m {
                let p = obs[j - 1];
                let mut v = row[j] + del;
                let d = row[j - 1] + sub[j - 1];
                if d < v {
                    v = d;
                }
                let ins = next[j - 1]
                    + if !one {
                        self.floor[j - 1]
                    } else if Some(p) == before || Some(p) == after {
                        insertion_cost(ref_, at, p, Some(e))
                    } else {
                        self.plain[j - 1]
                    };
                if ins < v {
                    v = ins;
                }
                next[j] = v;
                if v < min {
                    min = v;
                }
            }
            let next_m = next[m];
            if min < self.bar {
                self.walk(k, l, depth + 1, js::min(best, next_m));
            }
            k = l;
        }
    }
}

/// The fits `growing_fit(ref, start, end(start))` may find for `obs` below `bar`, for many starts at once: each start
/// whose fit may cost less than `bar`, with the least a fit of `obs` to the part of its reference walked may cost (a fit
/// that reads further may cost less), cheapest first. A start left out costs `bar` or more. `starts` are sorted by the
/// reference text from each start to its `end`, so starts that share their first phonemes sit together and are walked as
/// one branch of a trie: they share its DP rows, and since a row's cheapest cell bounds every row below it, a branch
/// whose row reaches `bar` is dropped whole. While a branch holds several starts, an insertion or deletion is priced at
/// the least it costs beside any neighbour (`indel_floor`); once it holds one, the reference prices them as `growing_fit`
/// does.
pub fn fit_bounds(ref_: &[char], starts: &[usize], end: &dyn Fn(usize) -> usize, obs: &[char], bar: f64) -> Vec<FitBound> {
    let m = obs.len();
    // Per heard phoneme: the least an insertion of it costs anywhere, and what it costs beside no run of it.
    let floor: Vec<f64> = obs.iter().map(|&p| indel_floor(p)).collect();
    let plain: Vec<f64> = obs.iter().map(|&p| indel_cost(p, false)).collect();
    let mut row0 = vec![0.0f64; m + 1];
    for j in 1..=m {
        row0[j] = row0[j - 1] + floor[j - 1];
    }
    let best0 = row0[m];
    let mut w = FitWalk { ref_, starts, end, obs, bar, m, floor, plain, subs: HashMap::new(), rows: vec![row0], found: Vec::new() };
    w.walk(0, starts.len(), 0, best0);
    let mut found = w.found;
    found.sort_by(|x, y| js::cmp_f64(x.bound, y.bound));
    found
}

/// Semi-global weighted alignment of all of `obs` against a substring of `ref_[lo, hi)`.
/// Word starts (`is_start`) are free; its end is free so an in-progress word can match.
pub fn align_substring(
    ref_: &[char],
    lo: usize,
    hi: usize,
    obs: &[char],
    is_start: impl Fn(usize) -> bool,
    options: &AlignOptions,
) -> Option<SpanAlignment> {
    let n = hi - lo;
    let m = obs.len();
    let w = m + 1;
    let mut d = vec![0.0f64; (n + 1) * w];
    let at = |i: usize, j: usize| i * w + j;
    let r = |i: usize| ref_[lo + i - 1];
    let ins_cost = |i: usize, j: usize| insertion_cost(ref_, lo + i, obs[j - 1], Some(hi)) + EDIT;
    let del_cost = |i: usize| deletion_cost(ref_, lo + i - 1) + EDIT;
    let sub = |i: usize, j: usize| if r(i) == obs[j - 1] { 0.0 } else { sub_cost(r(i), obs[j - 1]) + EDIT };
    let start_cost = |i: usize| {
        if is_start(lo + i) {
            0.0
        } else if options.strict_start {
            INF
        } else {
            MID_WORD_START
        }
    };
    let mut skip = vec![INF; m + 1];
    skip[0] = 0.0;
    if let Some(conf) = options.conf {
        for j in 1..=m {
            skip[j] = skip[j - 1] + js::math_round(UNIT * conf[j - 1]) + EDIT;
        }
    }

    // The fill below is the hot loop of global search; it reads costs from small tables instead of the closures above.
    let mut obs_code = vec![0usize; m + 1];
    let mut ins_base = vec![0.0f64; m + 1];
    for j in 1..=m {
        obs_code[j] = token_code(obs[j - 1]);
        ins_base[j] = indel_cost(obs[j - 1], false) + EDIT;
    }
    for i in 0..=n {
        let start = start_cost(i);
        let row = i * w;
        d[row] = start;
        // Insertion before ref[lo + i] only differs from its base cost beside a reference run of the same sound.
        let prev_code: Option<usize> = if lo + i > 0 { Some(token_code(ref_[lo + i - 1])) } else { None };
        let next_code: Option<usize> = if lo + i < hi { Some(token_code(ref_[lo + i])) } else { None };
        let del = if i > 0 { del_cost(i) } else { INF };
        let sub_row = if i > 0 { Some(sub_table(prev_code.unwrap())) } else { None };
        for j in 1..=m {
            let c = obs_code[j];
            let ins = if Some(c) == prev_code || Some(c) == next_code { ins_cost(i, j) } else { ins_base[j] };
            let mut best = js::min(d[row + j - 1] + ins, start + skip[j]);
            if let Some(sub_row) = &sub_row {
                best = js::min(best, d[row - w + j - 1] + sub_row[c]);
                best = js::min(best, d[row - w + j] + del);
            }
            d[row + j] = best;
        }
    }

    let mut end_i: Option<usize> = None;
    for i in 0..=n {
        if end_i.is_none() || d[at(i, m)] < d[at(end_i.unwrap(), m)] {
            end_i = Some(i);
        }
    }
    let end_i = end_i?;
    if d[at(end_i, m)] >= INF {
        return None;
    }

    let mut ops: Vec<AlignmentOp> = Vec::new();
    let mut i = end_i;
    let mut j = m;
    while j > 0 {
        let here = d[at(i, j)];
        if here == start_cost(i) + skip[j] {
            // Dropped leading phonemes stay in the path as insertions so the PER still counts them.
            for k in (1..=j).rev() {
                ops.push(AlignmentOp::Ins { obs: obs[k - 1], obs_at: k - 1 });
            }
            break;
        }
        if i > 0 && j > 0 && here == d[at(i - 1, j - 1)] + sub(i, j) {
            ops.push(if r(i) == obs[j - 1] {
                AlignmentOp::Match { ref_: r(i), ref_at: i - 1, obs_at: j - 1 }
            } else {
                AlignmentOp::Sub { ref_: r(i), obs: obs[j - 1], ref_at: i - 1, obs_at: j - 1 }
            });
            i -= 1;
            j -= 1;
        } else if i > 0 && here == d[at(i - 1, j)] + del_cost(i) {
            ops.push(AlignmentOp::Del { ref_: r(i), ref_at: i - 1 });
            i -= 1;
        } else {
            ops.push(AlignmentOp::Ins { obs: obs[j - 1], obs_at: j - 1 });
            j -= 1;
        }
    }
    ops.reverse();
    for o in ops.iter_mut() {
        match o {
            AlignmentOp::Match { ref_at, .. } | AlignmentOp::Sub { ref_at, .. } | AlignmentOp::Del { ref_at, .. } => *ref_at -= i,
            AlignmentOp::Ins { .. } => {}
        }
    }

    let length = end_i - i;
    let edits = ops.iter().filter(|o| o.is_edit()).count();
    let per = if length > 0 {
        edits as f64 / length as f64
    } else if edits > 0 {
        INF
    } else {
        0.0
    };
    Some(SpanAlignment { start: lo + i, end: lo + end_i, cost: d[at(end_i, m)].floor(), per, path: ops })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn plain_costs() {
        assert_eq!(sub_cost('ب', 'ب'), 0.0);
        assert_eq!(sub_cost('ه', 'ح'), 5.0);
        assert_eq!(sub_cost('ح', 'ه'), 5.0);
        assert_eq!(sub_cost('a', 'u'), 5.0);
        assert_eq!(sub_cost('ب', 'ت'), 10.0);
    }

    #[test]
    fn held_runs_collapse() {
        assert_eq!(collapse_held(&c("AAAنننن")), c("Aنن"));
        assert_eq!(collapse_held(&c("بب")), c("بب"));
    }

    #[test]
    fn lengthening_is_cheap() {
        let r = c("aAAb");
        assert_eq!(insertion_cost(&r, 1, 'A', None), LENGTH_CHANGE);
        assert_eq!(deletion_cost(&r, 1), LENGTH_CHANGE);
        assert_eq!(deletion_cost(&c("aAb"), 1), UNIT);
    }

    #[test]
    fn exact_substring_costs_nothing() {
        let r = c("بتثجحخ");
        let fit = align_substring(&r, 0, r.len(), &c("ثجح"), |o| o == 2, &AlignOptions { conf: None, strict_start: true }).unwrap();
        assert_eq!((fit.start, fit.end, fit.cost, fit.per), (2, 5, 0.0, 0.0));
    }

    #[test]
    fn growing_fit_agrees_with_align_substring() {
        let r: Arc<[char]> = c("بتثجحخدذر").into();
        let obs = c("بتثجخ");
        let mut g = growing_fit(r.clone(), 0, r.len());
        let mut prefix = Vec::new();
        for &p in &obs {
            g.push(p);
            prefix.push(p);
            let a = align_substring(&r, 0, r.len(), &prefix, |o| o == 0, &AlignOptions { conf: None, strict_start: true });
            assert_eq!(g.cost(), a.map(|a| a.cost));
        }
        assert_eq!(g.heard(), obs.len());
    }
}
