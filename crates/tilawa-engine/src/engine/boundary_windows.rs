//! Upstream `src/engine/boundary-windows.ts`: legal readings of a span and the flank windows to score it over.

use indexmap::IndexSet;
use std::collections::HashSet;

use super::reference::ReferenceIndex;

/// Legal pronunciations of one word: connected, then (`ref-v3`) pausal, wasl into the next ayah, and isolated.
pub fn legal_forms(index: &ReferenceIndex, wi: usize) -> Vec<Vec<char>> {
    let own: Vec<char> = index.phonemes[index.words[wi].start..index.words[wi].end].to_vec();
    if index.boundary.is_none() {
        return vec![own];
    }
    let mut set: IndexSet<Vec<char>> = IndexSet::new();
    set.insert(own);
    if let Some(f) = index.waqf_forms.get(wi) {
        for x in f {
            set.insert(x.clone());
        }
    }
    if let Some(Some(w)) = index.wasl_forms.get(wi) {
        // `wasl ? [wasl] : []`: an empty form is falsy upstream.
        if !w.is_empty() {
            set.insert(w.clone());
        }
    }
    if let Some(f) = index.word_forms.get(wi) {
        for x in f {
            set.insert(x.clone());
        }
    }
    set.into_iter().collect()
}

/// Readings of the words `ws` in order: the canonical one, each word in `vary` swapped to each of its legal forms, and
/// the first and last swapped together (a stop before the span and one after it). At most `cap` (upstream's default
/// is 12), canonical first.
pub fn legal_readings(index: &ReferenceIndex, ws: &[usize], vary: &HashSet<usize>, cap: usize) -> Vec<Vec<char>> {
    let base: Vec<Vec<char>> = ws.iter().map(|&wi| index.phonemes[index.words[wi].start..index.words[wi].end].to_vec()).collect();
    let mut out: IndexSet<Vec<char>> = IndexSet::new();
    out.insert(base.concat());
    for (i, &wi) in ws.iter().enumerate() {
        if vary.contains(&wi) {
            for f in legal_forms(index, wi) {
                let r: Vec<char> = base.iter().enumerate().flat_map(|(j, b)| if j == i { f.clone() } else { b.clone() }).collect();
                out.insert(r);
            }
        }
    }
    if ws.len() > 1 && vary.contains(&ws[0]) && vary.contains(&ws[ws.len() - 1]) {
        for f in legal_forms(index, ws[0]) {
            for g in legal_forms(index, ws[ws.len() - 1]) {
                let r: Vec<char> = base
                    .iter()
                    .enumerate()
                    .flat_map(|(j, b)| if j == 0 { f.clone() } else if j == ws.len() - 1 { g.clone() } else { b.clone() })
                    .collect();
                out.insert(r);
            }
        }
    }
    out.into_iter().take(cap).collect()
}

/// Flank windows to score an error over: the decoded `[f0, f1)`, the same with each edge snapped to the nearest heard
/// `|` boundary within `snap` frames, and their intersection. Distinct, at least 2 frames, inside `[lo, hi)`; at most `max`.
pub fn boundary_windows(f0: i64, f1: i64, boundaries: &[i64], snap: i64, max: usize, lo: i64, hi: i64) -> Vec<(i64, i64)> {
    let to = |f: i64| {
        let mut best = f;
        let mut gap = snap + 1;
        for &b in boundaries {
            if (b - f).abs() < gap {
                gap = (b - f).abs();
                best = b;
            }
        }
        best
    };
    let s0 = to(f0);
    let s1 = to(f1);
    let mut out: Vec<(i64, i64)> = vec![(f0, f1)];
    for w in [(s0, s1), (f0.max(s0), f1.min(s1))] {
        if out.len() >= max {
            break;
        }
        if w.1 - w.0 < 2 || w.0 < lo || w.1 > hi {
            continue;
        }
        if !out.iter().any(|&(a, b)| a == w.0 && b == w.1) {
            out.push(w);
        }
    }
    out
}
