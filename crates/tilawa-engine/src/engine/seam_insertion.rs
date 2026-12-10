//! Upstream `src/engine/seam-insertion.ts`: closed seam CTC lattice with an optional exact word between the two text
//! sides.

use std::collections::HashSet;

use indexmap::IndexMap;

use super::ctc::PosteriorFrames;

fn add(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        b
    } else if b == f64::NEG_INFINITY {
        a
    } else {
        crate::js::max(a, b) + (-(a - b).abs()).exp().ln_1p()
    }
}

#[derive(Clone, Copy)]
struct Arc {
    src: usize,
    dst: usize,
    cost: f64,
    insertion: bool,
}

struct Word {
    first: Vec<usize>,
    last: Vec<usize>,
    blank: usize,
}

struct Lattice {
    labels: Vec<usize>,
    arcs: Vec<Arc>,
    seen: HashSet<(usize, usize, u64, bool)>,
}

impl Lattice {
    fn state(&mut self, label: usize) -> usize {
        self.labels.push(label);
        self.labels.len() - 1
    }
    fn arc(&mut self, src: usize, dst: usize, cost: f64, insertion: bool) {
        if self.seen.insert((src, dst, cost.to_bits(), insertion)) {
            self.arcs.push(Arc { src, dst, cost, insertion });
        }
    }
    fn connect(&mut self, sources: &[usize], first: &[usize], cost: f64, insertion: bool, repeat: bool) {
        for &src in sources {
            for &dst in first {
                // Ordinary CTC needs a blank between equal labels. Existing repeat arcs
                // permit re-entering a different state even when its label is equal.
                if src != dst && (repeat || self.labels[src] == 0 || self.labels[src] != self.labels[dst]) {
                    self.arc(src, dst, cost, insertion);
                }
            }
        }
    }
    fn word(&mut self, forms: &[Vec<usize>], sources: &[usize], inserted: bool, insertion_cost: f64, repeats: bool) -> Word {
        let blank = self.state(0);
        let mut first: Vec<usize> = Vec::new();
        let mut last: Vec<usize> = Vec::new();
        let mut unique: IndexMap<&Vec<usize>, &Vec<usize>> = IndexMap::new();
        for f in forms {
            unique.insert(f, f);
        }
        for form in unique.values() {
            let mut prev = usize::MAX;
            for (i, &label) in form.iter().enumerate() {
                let current = self.state(label);
                if i == 0 {
                    first.push(current);
                } else {
                    let between = self.state(0);
                    self.arc(prev, between, 0.0, false);
                    self.arc(between, current, 0.0, false);
                    if self.labels[prev] != self.labels[current] {
                        self.arc(prev, current, 0.0, false);
                    }
                }
                prev = current;
            }
            last.push(prev);
            self.arc(prev, blank, 0.0, false);
        }
        self.connect(sources, &first, if inserted { insertion_cost } else { 0.0 }, inserted, false);
        if repeats {
            let mut srcs = last.clone();
            srcs.push(blank);
            self.connect(&srcs, &first, 0.0, false, true);
        }
        Word { first, last, blank }
    }
    fn side(&mut self, forms: &[Vec<Vec<usize>>], sources: &[usize], insertion_cost: f64, repeats: bool) -> Word {
        let mut first: Vec<usize> = Vec::new();
        let mut tail: Option<Word> = None;
        let mut sources: Vec<usize> = sources.to_vec();
        for variants in forms {
            let t = self.word(variants, &sources, false, insertion_cost, repeats);
            if first.is_empty() {
                first = t.first.clone();
            }
            sources = t.last.clone();
            sources.push(t.blank);
            tail = Some(t);
        }
        if repeats {
            self.connect(&sources, &first, 0.0, false, true);
        }
        tail.expect("non-empty side")
    }
}

/// Closed seam CTC lattice with an optional exact word between the two text sides.
/// Each word may have attested pronunciation variants. Word and contiguous side
/// repeats use today's repeat transitions. No repeat crosses the optional word,
/// so its entrance is traversed at most once. Its marginal is the forward-backward
/// mass through that entrance, summed over all frame timings, divided by total mass.
/// Blank runs are shared at boundaries, including the no-insertion boundary; there
/// is no epsilon path that counts the same blank timing twice. No phone-loop filler.
/// Labels are token ids (> 0); `repeats` upstream's default is `true`.
#[allow(clippy::too_many_arguments)]
pub fn seam_insertion_marginal(
    frames: &PosteriorFrames,
    before: &[Vec<Vec<usize>>],
    candidate: &[Vec<usize>],
    after: &[Vec<Vec<usize>>],
    from: i64,
    to: i64,
    insertion_cost: f64,
    repeats: bool,
) -> Option<f64> {
    if before.is_empty() || after.is_empty() || candidate.is_empty() || !insertion_cost.is_finite() || from < frames.start_frame() || to > frames.end_frame() || to <= from {
        return None;
    }
    let bad = |g: &Vec<Vec<usize>>| g.is_empty() || g.iter().any(|f| f.is_empty() || f.contains(&0));
    if before.iter().any(bad) || bad(&candidate.to_vec()) || after.iter().any(bad) {
        return None;
    }
    let mut lat = Lattice { labels: vec![0], arcs: Vec::new(), seen: HashSet::new() };
    let left = lat.side(before, &[0], insertion_cost, repeats);
    let mut boundary = left.last.clone();
    boundary.push(left.blank);
    let extra = lat.word(candidate, &boundary, true, insertion_cost, repeats);
    // Direct no-word transitions avoid an epsilon skip and duplicate blank runs.
    let mut right_sources = boundary.clone();
    right_sources.extend(extra.last.iter());
    right_sources.push(extra.blank);
    let right = lat.side(after, &right_sources, insertion_cost, repeats);
    let mut finals = right.last.clone();
    finals.push(right.blank);
    let n_states = lat.labels.len();
    for s in 0..n_states {
        lat.arc(s, s, 0.0, false);
    }
    let (labels, arcs) = (&lat.labels, &lat.arcs);
    let s_count = labels.len();
    let t_len = (to - from) as usize;
    let mut alpha: Vec<Vec<f64>> = vec![vec![f64::NEG_INFINITY; s_count]];
    alpha[0][0] = 0.0;
    for t in 0..t_len {
        let row = frames.row(from + t as i64);
        let mut next = vec![f64::NEG_INFINITY; s_count];
        if labels.iter().any(|&p| p >= row.len()) {
            return None;
        }
        for a in arcs {
            next[a.dst] = add(next[a.dst], alpha[t][a.src] - a.cost + row[labels[a.dst]]);
        }
        alpha.push(next);
    }
    let mut z = f64::NEG_INFINITY;
    for &s in &finals {
        z = add(z, alpha[t_len][s]);
    }
    if !z.is_finite() {
        return None;
    }
    let mut beta = vec![f64::NEG_INFINITY; s_count];
    let mut used = f64::NEG_INFINITY;
    for &s in &finals {
        beta[s] = 0.0;
    }
    for t in (0..t_len).rev() {
        let mut prev = vec![f64::NEG_INFINITY; s_count];
        let row = frames.row(from + t as i64);
        for a in arcs {
            let b = -a.cost + row[labels[a.dst]] + beta[a.dst];
            prev[a.src] = add(prev[a.src], b);
            if a.insertion {
                used = add(used, alpha[t][a.src] + b);
            }
        }
        beta = prev;
    }
    Some(crate::js::max(0.0, crate::js::min(1.0, (used - z).exp())))
}
