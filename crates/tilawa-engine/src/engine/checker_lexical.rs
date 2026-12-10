//! Upstream `src/engine/checker-lexical.ts`: the checker's lexical view of the reference. Which whole-word
//! pronunciations are attested, whether a heard string is one of them, an ending-only difference, a dropped suffix, a
//! surplus mushaf word, or an alternative word.
//!
//! Strings. Upstream works on JS strings of single-unit phonemes; here the internals are `Vec<char>` (docs/PORTING.md).
//! The public methods take `&str` for what upstream calls `heard` / `observed` / `expected` (the checker builds them
//! from phoneme chars) and return phoneme text as `Vec<char>`. Word indices are `usize`.
//!
//! Upstream caches one instance per `ReferenceIndex` in a `WeakMap`; here [`lexical_words`] builds a fresh
//! [`LexicalWords`] (which owns what it needs, no borrow of the index), so the caller keeps it and shares it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexSet;

use super::fuzzy::{collapse_held, deletion_cost, insertion_cost, is_consonant, sub_cost, UNIT};
use super::reference::{ReferenceIndex, ReferenceWord};

/// A grammatical ending (ـما, a case vowel on top of it) stays at the tail. Longer than this, the divergence is the
/// stem and the ordinary consonant rules own it.
const END: usize = 4;

/// Sukun and pause marks. They are not consonants; a spelled word stays the same word without them.
const MARK: [char; 3] = ['\u{687}', '\u{6dc}', '\u{619}'];

type Chars = Vec<char>;

fn form_chars(s: &[char]) -> Chars {
    collapse_held(s)
}

/// `form(s)` for a string argument.
fn form(s: &str) -> Chars {
    let v: Chars = s.chars().collect();
    collapse_held(&v)
}

struct Residual {
    stem: Chars,
    sa: Chars,
    sb: Chars,
}

/// Common stem, then two short tails. The stem has to outlast either tail, so a short shared prefix is not an ending.
fn residual(a: &[char], b: &[char]) -> Option<Residual> {
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    let sa = &a[i..];
    let sb = &b[i..];
    if i == 0 || sa.len() > END || sb.len() > END || i <= sa.len() || i <= sb.len() {
        return None;
    }
    Some(Residual { stem: a[..i].to_vec(), sa: sa.to_vec(), sb: sb.to_vec() })
}

fn consonants_of(s: &[char]) -> Chars {
    s.iter().copied().filter(|&c| is_consonant(c)).collect()
}

/// One side adds or drops consonants and the other side is only vowels, madd or a waqf mark. A substitution is neither.
fn end_segment(sa: &[char], sb: &[char]) -> Option<Chars> {
    let ca = consonants_of(sa);
    let cb = consonants_of(sb);
    if ca.is_empty() == cb.is_empty() {
        return None;
    }
    Some(if !ca.is_empty() { ca } else { cb })
}

/// Cost of the tails only. The matched stem stays put, so a following vowel cannot be rewritten into the consonant.
fn ending_cost(stem: &[char], sa: &[char], sb: &[char]) -> f64 {
    let mut ref_: Chars = stem.to_vec();
    ref_.extend_from_slice(sa);
    let base = stem.len();
    let n = sa.len();
    let m = sb.len();
    let end = Some(ref_.len());
    let mut row = vec![0.0f64; m + 1];
    for j in 1..=m {
        row[j] = row[j - 1] + insertion_cost(&ref_, base, sb[j - 1], end);
    }
    for i in 1..=n {
        let mut next = vec![0.0f64; m + 1];
        next[0] = row[0] + deletion_cost(&ref_, base + i - 1);
        for j in 1..=m {
            next[j] = (row[j - 1] + sub_cost(sa[i - 1], sb[j - 1]))
                .min(row[j] + deletion_cost(&ref_, base + i - 1))
                .min(next[j - 1] + insertion_cost(&ref_, base + i, sb[j - 1], end));
        }
        row = next;
    }
    row[m]
}

#[derive(Clone, Copy)]
struct ConsonantAt {
    at: usize,
    run: i64,
}

/// Align individual consonants independently of vowels, using the existing costs. Hard edits sharing an original
/// contiguous run on either side count as one independent change. This keeps a doubled identity change together
/// without inventing edits when vowels split a run, or erasing separate changes on both sides of a vowel.
///
/// `expected` and `observed` are phoneme strings (`&str`); both are `form`ed first, as upstream does.
pub fn hard_consonant_edits(expected: &str, observed: &str) -> f64 {
    hard_consonant_edits_chars(&form(expected), &form(observed))
}

/// [`hard_consonant_edits`] on phoneme chars.
pub fn hard_consonant_edits_chars(expected: &[char], observed: &[char]) -> f64 {
    let a = form_chars(expected);
    let b = form_chars(observed);
    let consonants = |s: &[char]| {
        let mut out: Vec<ConsonantAt> = Vec::new();
        let mut run: i64 = -1;
        for i in 0..s.len() {
            if is_consonant(s[i]) {
                if i == 0 || s[i - 1] != s[i] {
                    run += 1;
                }
                out.push(ConsonantAt { at: i, run });
            }
        }
        out
    };
    let r = consonants(&a);
    let o = consonants(&b);
    let width = o.len() + 1;
    // Only the current reference/observed runs can receive future edits. Preserve five frontier states so a later
    // substitution can join their components before they close: none, R, O, R/O separate, R/O joined.
    let cell = |i: usize, j: usize, state: usize| (i * width + j) * 5 + state;
    let mut cost = vec![f64::INFINITY; (r.len() + 1) * width * 5];
    let mut closed = vec![f64::INFINITY; cost.len()];
    cost[0] = 0.0;
    closed[0] = 0.0;
    for i in 0..=r.len() {
        for j in 0..=o.len() {
            for state in 0..5usize {
                let from = cell(i, j, state);
                if !cost[from].is_finite() {
                    continue;
                }
                let mut step = |di: usize, dj: usize, charge: f64| {
                    let mut active_r = state == 1 || state >= 3;
                    let mut active_o = state == 2 || state >= 3;
                    let mut joined = state == 4;
                    if charge >= UNIT {
                        if di != 0 {
                            active_r = true;
                        }
                        if dj != 0 {
                            active_o = true;
                        }
                        if di != 0 && dj != 0 {
                            joined = true;
                        }
                    }
                    let ni = i + di;
                    let nj = j + dj;
                    let keep_r = active_r && ni < r.len() && r.get(i).map(|x| x.run) == Some(r[ni].run);
                    let keep_o = active_o && nj < o.len() && o.get(j).map(|x| x.run) == Some(o[nj].run);
                    let finished = if joined {
                        f64::from(u8::from(!keep_r && !keep_o))
                    } else {
                        f64::from(u8::from(active_r && !keep_r)) + f64::from(u8::from(active_o && !keep_o))
                    };
                    let next = if keep_r && keep_o {
                        if joined { 4 } else { 3 }
                    } else if keep_r {
                        1
                    } else if keep_o {
                        2
                    } else {
                        0
                    };
                    let to = cell(ni, nj, next);
                    let c = cost[from] + charge;
                    let h = closed[from] + finished;
                    if c < cost[to] || (c == cost[to] && h < closed[to]) {
                        cost[to] = c;
                        closed[to] = h;
                    }
                };
                if i < r.len() && j < o.len() {
                    step(1, 1, sub_cost(a[r[i].at], b[o[j].at]));
                }
                if i < r.len() {
                    step(1, 0, deletion_cost(&a, r[i].at));
                }
                if j < o.len() {
                    let at = r.get(i).map_or(a.len(), |x| x.at);
                    step(0, 1, insertion_cost(&a, at, b[o[j].at], None));
                }
            }
        }
    }
    closed[cell(r.len(), o.len(), 0)]
}

/// What `ending` found: the heard word is another mushaf form reached by an ending that carries a consonant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ending {
    pub observed_consonant: bool,
}

/// The `context` of `alternative`: the written text just before and after the span (`before` / `after` upstream).
#[derive(Debug, Clone, Copy, Default)]
pub struct AlternativeContext<'a> {
    pub before: Option<&'a str>,
    pub after: Option<&'a str>,
}

/// Shared by checker instances; only supported reference pronunciations enter the whole-word vocabulary.
pub struct LexicalWords {
    words: Vec<ReferenceWord>,
    phonemes: Arc<[char]>,
    isolated_word_forms: Vec<Chars>,
    forms: Vec<Vec<Chars>>,
    isolated: HashSet<Chars>,
    connected: HashMap<Chars, HashSet<(char, char)>>,
    raw_by_form: HashMap<Chars, Vec<Chars>>,
    /// Forms that share a stem and differ by a short tail. Queried from the written word's own tail, never from a verse.
    by_stem: HashMap<Chars, Vec<Chars>>,
    word_norms: Vec<Vec<Chars>>,
    by_skel: HashMap<Chars, Vec<Chars>>,
}

/// `lexicalWords(index)`.
pub fn lexical_words(index: &ReferenceIndex) -> LexicalWords {
    LexicalWords::new(index)
}

fn context_key(before: Option<char>, after: Option<char>) -> (char, char) {
    (before.unwrap_or('^'), after.unwrap_or('$'))
}

fn boundary(text: &[char], before: bool) -> Option<char> {
    let f = form_chars(text);
    if before { f.last().copied() } else { f.first().copied() }
}

/// Sukun and pause marks removed, held runs collapsed.
fn norm(s: &[char]) -> Chars {
    let kept: Chars = s.iter().copied().filter(|c| !MARK.contains(c)).collect();
    collapse_held(&kept)
}

fn skel(s: &[char]) -> Chars {
    consonants_of(s)
}

/// Same consonants, and vowels only where the sounds differ. A shorter string is not that word.
fn same(a: &[char], b: &[char]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        if a[i] == b[i] {
            continue;
        }
        if is_consonant(a[i]) || is_consonant(b[i]) || sub_cost(a[i], b[i]) >= UNIT {
            return false;
        }
    }
    true
}

fn uniq(v: Vec<Chars>) -> Vec<Chars> {
    let set: IndexSet<Chars> = v.into_iter().collect();
    set.into_iter().collect()
}

impl LexicalWords {
    fn new(index: &ReferenceIndex) -> LexicalWords {
        let phonemes = index.phonemes.clone();
        let words: Vec<ReferenceWord> = index.words.clone();
        let isolated_word_forms: Vec<Chars> = index.isolated_word_forms.clone();
        let forms: Vec<Vec<Chars>> = index
            .words
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let mut set: IndexSet<Chars> = IndexSet::new();
                let own = &index.phonemes[w.start..w.end];
                if !own.is_empty() {
                    set.insert(form_chars(own));
                }
                for f in index.word_forms.get(i).into_iter().flatten() {
                    if !f.is_empty() {
                        set.insert(form_chars(f));
                    }
                }
                set.into_iter().collect()
            })
            .collect();
        let isolated: HashSet<Chars> =
            index.isolated_word_forms.iter().filter(|f| !f.is_empty()).map(|f| form_chars(f)).collect();
        let mut this = LexicalWords {
            words,
            phonemes,
            isolated_word_forms,
            forms,
            isolated,
            connected: HashMap::new(),
            raw_by_form: HashMap::new(),
            by_stem: HashMap::new(),
            word_norms: Vec::new(),
            by_skel: HashMap::new(),
        };
        for wi in 0..this.words.len() {
            let w = this.words[wi];
            if w.start == w.end {
                continue;
            }
            let before = this.neighbor(wi, -1);
            let after = this.neighbor(wi, 1);
            let key = context_key(
                if before < 0 { None } else { boundary(this.word(before as usize), true) },
                if after < 0 { None } else { boundary(this.word(after as usize), false) },
            );
            let text = form_chars(this.word(wi));
            this.connected.entry(text).or_default().insert(key);
        }
        let mut attested: IndexSet<Chars> = IndexSet::new();
        for list in &this.forms {
            for f in list {
                if !f.is_empty() {
                    attested.insert(f.clone());
                }
            }
        }
        for list in &index.word_forms {
            for raw in list {
                if !raw.is_empty() {
                    let key = form_chars(raw);
                    let have = this.raw_by_form.entry(key).or_default();
                    if !have.contains(raw) {
                        have.push(raw.clone());
                    }
                }
            }
        }
        for f in &attested {
            let mut n = 0;
            while n <= END && n < f.len() {
                let stem = &f[..f.len() - n];
                if stem.len() > n {
                    this.by_stem.entry(stem.to_vec()).or_default().push(f.clone());
                }
                n += 1;
            }
        }
        this.word_norms =
            this.forms.iter().map(|list| uniq(list.iter().map(|f| norm(f)).filter(|n| !n.is_empty()).collect())).collect();
        for list in &this.word_norms {
            for n in list {
                let sk = skel(n);
                if sk.len() < 2 {
                    continue;
                }
                match this.by_skel.get_mut(&sk) {
                    None => {
                        this.by_skel.insert(sk, vec![n.clone()]);
                    }
                    Some(have) => {
                        if !have.contains(n) {
                            have.push(n.clone());
                        }
                    }
                }
            }
        }
        this
    }

    fn word(&self, wi: usize) -> &[char] {
        &self.phonemes[self.words[wi].start..self.words[wi].end]
    }

    fn same_ayah(&self, a: usize, b: i64) -> bool {
        b >= 0
            && (b as usize) < self.words.len()
            && self.words[a].surah == self.words[b as usize].surah
            && self.words[a].ayah == self.words[b as usize].ayah
    }

    fn neighbor(&self, wi: usize, direction: i64) -> i64 {
        let mut at = wi as i64 + direction;
        while self.same_ayah(wi, at) && self.words[at as usize].start == self.words[at as usize].end {
            at += direction;
        }
        if self.same_ayah(wi, at) { at } else { -1 }
    }

    /// `heard` is one of the word's own pronunciations (after `form`).
    pub fn matches(&self, wi: usize, heard: &str) -> bool {
        self.forms[wi].contains(&form(heard))
    }

    /// Plain-nasal realizations of tajweed ikhfaa (`ں` -> `ن`) and iqlab/ikhfaa-shafawi (`۾` -> `ن`/`م`) are the same word.
    fn tajweed_variants(own: &[Chars]) -> Vec<Chars> {
        let mut out: IndexSet<Chars> = own.iter().cloned().collect();
        for f in own {
            let has_a = f.contains(&'\u{6ba}');
            let has_b = f.contains(&'\u{6fe}');
            if has_a || has_b {
                out.insert(f.iter().map(|&c| if c == '\u{6ba}' || c == '\u{6fe}' { 'ن' } else { c }).collect());
                if has_b {
                    out.insert(
                        f.iter()
                            .map(|&c| match c {
                                '\u{6ba}' => 'ن',
                                '\u{6fe}' => 'م',
                                c => c,
                            })
                            .collect(),
                    );
                }
            }
        }
        out.into_iter().collect()
    }

    /// The heard word is another mushaf form that the written word reaches by adding or dropping an ending, and that
    /// ending carries a consonant. Waqf and a held vowel change only vowels, tanween or a pause mark, which is one of
    /// this word's own forms or has no consonant to anchor.
    pub fn ending(&self, wi: usize, heard_raw: &str) -> Option<Ending> {
        let heard = form(heard_raw);
        let own = &self.forms[wi];
        if heard.is_empty() || own.is_empty() {
            return None;
        }
        let own_all = Self::tajweed_variants(own);
        if own_all.contains(&heard) {
            return None;
        }
        // A vowel-only or pause-mark tail of any own pronunciation (or its plain-nasal realization) is this word, not a different one.
        if own_all.iter().any(|f| residual(f, &heard).is_some_and(|r| end_segment(&r.sa, &r.sb).is_none())) {
            return None;
        }
        let mut written: Option<(&Chars, f64)> = None;
        for f in own {
            let Some(r) = residual(f, &heard) else { continue };
            if end_segment(&r.sa, &r.sb).is_none() {
                continue;
            }
            let cost = ending_cost(&r.stem, &r.sa, &r.sb);
            if written.is_none_or(|(_, c)| cost < c) {
                written = Some((f, cost));
            }
        }
        let (wf, wcost) = written?;
        if wcost < UNIT {
            return None;
        }
        let mut best = f64::INFINITY;
        let mut stems: IndexSet<Chars> = IndexSet::new();
        let mut n = 0;
        while n <= END && n < wf.len() {
            let stem = &wf[..wf.len() - n];
            if stem.len() > n {
                stems.insert(stem.to_vec());
            }
            n += 1;
        }
        for stem in &stems {
            for alt in self.by_stem.get(stem).into_iter().flatten() {
                if own.contains(alt) {
                    continue;
                }
                let Some(from_written) = residual(wf, alt) else { continue };
                if end_segment(&from_written.sa, &from_written.sb).is_none() {
                    continue;
                }
                let Some(from_heard) = residual(alt, &heard) else { continue };
                best = best.min(ending_cost(&from_heard.stem, &from_heard.sa, &from_heard.sb));
            }
        }
        // The other form has to beat the written word by a consonant, not by a cheaper way to spell the same tail.
        if wcost - best < UNIT {
            return None;
        }
        let difference = residual(wf, &heard)?;
        Some(Ending { observed_consonant: !consonants_of(&difference.sb).is_empty() })
    }

    /// Attested pronunciations reached by dropping a consonant-bearing ending from this word. A pause or a held vowel
    /// drops no consonant, so waqf and اذهبا→اذهب are not here. The raw strings keep madd and ghunna runs; the checker
    /// aligns them with the next word so one heard consonant cannot pay for both.
    pub fn dropped_suffixes(&self, wi: usize) -> Vec<Chars> {
        let written = form_chars(self.word(wi));
        let own = &self.forms[wi];
        if written.is_empty() || own.is_empty() {
            return Vec::new();
        }
        let mut stems: IndexSet<Chars> = IndexSet::new();
        let mut n = 0;
        while n <= END && n < written.len() {
            let stem = &written[..written.len() - n];
            if stem.len() > n {
                stems.insert(stem.to_vec());
            }
            n += 1;
        }
        let mut out: Vec<Chars> = Vec::new();
        let mut seen: HashSet<Chars> = HashSet::new();
        for stem in &stems {
            for alt in self.by_stem.get(stem).into_iter().flatten() {
                if own.contains(alt) || alt.len() >= written.len() {
                    continue;
                }
                let Some(r) = residual(&written, alt) else { continue };
                if consonants_of(&r.sa).is_empty() || !consonants_of(&r.sb).is_empty() {
                    continue;
                }
                for raw in self.raw_by_form.get(alt).into_iter().flatten() {
                    if !seen.insert(raw.clone()) {
                        continue;
                    }
                    out.push(raw.clone());
                }
            }
        }
        out
    }

    fn near_ids(&self, wi: usize) -> Vec<usize> {
        let empty = |i: usize| self.words[i].start == self.words[i].end;
        let mut before: Vec<usize> = Vec::new();
        let mut after: Vec<usize> = Vec::new();
        let mut i = wi as i64 - 1;
        while i >= 0 && before.len() < 3 {
            if !empty(i as usize) {
                before.push(i as usize);
            }
            i -= 1;
        }
        let mut i = wi + 1;
        while i < self.words.len() && after.len() < 3 {
            if !empty(i) {
                after.push(i);
            }
            i += 1;
        }
        before.reverse();
        let mut ids = before;
        ids.push(wi);
        ids.extend(after);
        if empty(wi) { ids.into_iter().filter(|&i| i != wi).collect() } else { ids }
    }

    /// The span is a word, a prefix, or a contiguous run of words within ±3 of `wi`. Restarts and false starts
    /// spell that neighbourhood; an added word does not.
    fn explains_seam(&self, wi: usize, heard: &str, fragments: bool) -> bool {
        let heard_chars: Chars = heard.chars().collect();
        let n = norm(&heard_chars);
        if n.is_empty() {
            return true;
        }
        let ids = self.near_ids(wi);
        let lists: Vec<Vec<Chars>> = ids
            .iter()
            .map(|&i| {
                if fragments {
                    let mut v: Vec<Chars> = self.word_norms[i].clone();
                    v.push(norm(self.isolated_word_forms.get(i).map_or(&[][..], |f| &f[..])));
                    uniq(v.into_iter().filter(|f| !f.is_empty()).collect())
                } else {
                    self.word_norms[i].clone()
                }
            })
            .collect();
        let matches = |f: &[char]| {
            if fragments {
                let mut a = 0;
                while a + n.len() <= f.len() {
                    if same(&n, &f[a..a + n.len()]) {
                        return true;
                    }
                    a += 1;
                }
                return false;
            }
            same(&n, f) || (n.len() < f.len() && same(&n, &f[..n.len()]))
        };
        for list in &lists {
            for f in list {
                if matches(f) {
                    return true;
                }
            }
        }
        for a in 0..ids.len() {
            let mut combos: Vec<Chars> = vec![Vec::new()];
            let mut b = a;
            while b < ids.len() && b < a + 4 {
                let mut next: Vec<Chars> = Vec::new();
                for c in &combos {
                    for f in &lists[b] {
                        let mut s = c.clone();
                        s.extend_from_slice(f);
                        next.push(s);
                    }
                }
                let un = uniq(next);
                if b > a {
                    for acc in &un {
                        if matches(acc) {
                            return true;
                        }
                    }
                }
                combos = un.into_iter().take(8).collect();
                b += 1;
            }
        }
        false
    }

    /// A whole mushaf word of at least two consonants, equal under soft costs only: no hard consonant edit and no
    /// dropped or added phone. `None` when the span is a neighbour, a neighbour prefix, or a run within ±3.
    pub fn surplus_word(&self, wi: usize, heard: &str) -> Option<Chars> {
        let heard_chars: Chars = heard.chars().collect();
        let n = norm(&heard_chars);
        let sk = skel(&n);
        if sk.len() < 2 {
            return None;
        }
        for f in self.by_skel.get(&sk).into_iter().flatten() {
            if same(&n, f) {
                return if self.explains_seam(wi, heard, false) { None } else { Some(f.clone()) };
            }
        }
        None
    }

    /// A substring of the nearby text can leave enough of its word to beat total omission.
    /// Excision must not call that fragment surplus, even when it is itself an attested word.
    pub fn fragment_of_seam(&self, wi: usize, heard: &str) -> bool {
        self.explains_seam(wi, heard, true)
    }

    pub fn alternative(&self, wi: usize, heard: &str, context: Option<AlternativeContext<'_>>) -> bool {
        let normalized = form(heard);
        let key = context.map(|c| {
            let b = c.before.and_then(|b| boundary(&b.chars().collect::<Chars>(), true));
            let a = c.after.and_then(|a| boundary(&a.chars().collect::<Chars>(), false));
            context_key(b, a)
        });
        let known = self.isolated.contains(&normalized)
            || key.is_some_and(|k| self.connected.get(&normalized).is_some_and(|s| s.contains(&k)));
        let forms = &self.forms[wi];
        known
            && !self.matches(wi, heard)
            && !forms.is_empty()
            && forms.iter().all(|expected| hard_consonant_edits_chars(expected, &normalized) >= 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_edits_identity_and_substitution() {
        assert_eq!(hard_consonant_edits("كتب", "كتب"), 0.0);
        assert_eq!(hard_consonant_edits("كتب", "كتر"), 1.0);
    }

    #[test]
    fn residual_needs_a_stem_that_outlasts_the_tails() {
        let a: Chars = "كتبما".chars().collect();
        let b: Chars = "كتب".chars().collect();
        let r = residual(&a, &b).unwrap();
        assert_eq!(r.sa.len(), 2);
        assert!(r.sb.is_empty());
        let c: Chars = "كب".chars().collect();
        assert!(residual(&a, &c).is_none());
    }

    #[test]
    fn same_ignores_soft_vowel_differences_only() {
        let a: Chars = "كَتب".chars().collect();
        let b: Chars = "كُتب".chars().collect();
        assert!(same(&a, &b));
        let c: Chars = "كَتر".chars().collect();
        assert!(!same(&a, &c));
    }
}
