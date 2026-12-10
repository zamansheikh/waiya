//! Upstream `src/engine/seam-excision.ts`: counterfactual neighbour fits at a seam.

use super::ayah_ledger::hypothesis;
use super::ctc::PosteriorFrames;

/// A held nasal after phones tentatively excised as surplus is a stopped nun, not
/// the previous word's tail. A bare nasal at the span's edge still strips normally.
/// The counterfactual neighbour fit must establish that these phones are surplus.
/// (`/([^ۦۥں۾ڇؙۜ])ں+/gu` -> `$1ن`: a run of `ں` after any char not in the set, replaced whole.)
pub fn surplus_nasal(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let excluded = |c: char| "ۦۥں۾ڇؙۜ".contains(c);
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !excluded(c) && i + 1 < chars.len() && chars[i + 1] == 'ں' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] == 'ں' {
                j += 1;
            }
            out.push(c);
            out.push('ن');
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

/// Closed read versus each neighbour omitted, on the same remaining frames.
/// Each word may use its canonical or pausal form. Both competitors get the same
/// choices and contiguous word-repeat arcs; neither has a filler path. The third
/// word is right context, not another neighbour being certified.
pub fn excised_neighbour_margins(
    frames: &PosteriorFrames,
    id_of: &dyn Fn(char) -> usize,
    forms: &[Vec<Vec<char>>],
    from: i64,
    to: i64,
    cut: (i64, i64),
) -> Option<Vec<f64>> {
    if forms.len() != 3 || forms.iter().any(|f| f.is_empty()) || from < frames.start_frame() || to > frames.end_frame() || cut.0 < from || cut.1 > to || cut.1 <= cut.0 {
        return None;
    }
    let best = |drop: i64| {
        let mut nll = f64::INFINITY;
        let mut paths: Vec<Vec<Vec<char>>> = vec![vec![]];
        for (i, form) in forms.iter().enumerate() {
            if i as i64 == drop {
                continue;
            }
            let prev = std::mem::take(&mut paths);
            for path in &prev {
                for f in form {
                    let mut p = path.clone();
                    p.push(f.clone());
                    paths.push(p);
                }
            }
        }
        for path in &paths {
            // Singleton groups give exactly the ledger's word-repeat arcs, without
            // inventing a repeat of a partial ayah across this seam.
            let groups: Vec<Vec<Vec<char>>> = path.iter().map(|p| vec![p.clone()]).collect();
            let h = hypothesis(&groups, id_of);
            nll = crate::js::min(nll, frames.nll(&h.ids, from, to, Some(&h.repeats), Some(cut)));
        }
        nll
    };
    let read = best(-1);
    if !read.is_finite() {
        return None;
    }
    Some(vec![best(0) - read, best(1) - read])
}
