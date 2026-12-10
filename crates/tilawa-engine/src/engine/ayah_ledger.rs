//! Upstream `src/engine/ayah-ledger.ts`: the closed read-versus-skip forward sum for a never-read ayah.

use super::ctc::PosteriorFrames;

/// One closed hypothesis over stored posteriors: ayahs in mushaf order, each word a contiguous
/// repeat arc and each ayah one too. The same forward sum the parallel phrase graph uses, plus
/// those repeat arcs. There is no phone-loop filler.
pub struct Hypothesis {
    pub ids: Vec<usize>,
    pub repeats: Vec<(i64, i64)>,
}

pub fn hypothesis(ayahs: &[Vec<Vec<char>>], id_of: &dyn Fn(char) -> usize) -> Hypothesis {
    let mut ids: Vec<usize> = Vec::new();
    let mut repeats: Vec<(i64, i64)> = Vec::new();
    fn span(ids: &[usize], repeats: &mut Vec<(i64, i64)>, start: usize) {
        let end = ids.len() as i64 - 1;
        if end >= start as i64 {
            repeats.push((start as i64, end));
        }
    }
    for words in ayahs {
        let ayah_start = ids.len();
        for word in words {
            if word.is_empty() {
                continue;
            }
            let start = ids.len();
            for &phone in word {
                ids.push(id_of(phone));
            }
            if ids.len() > start {
                span(&ids, &mut repeats, start);
            }
        }
        if ids.len() > ayah_start {
            span(&ids, &mut repeats, ayah_start);
        }
    }
    Hypothesis { ids, repeats }
}

/// How many nats the in-order text with `ayahs[drop]` removed beats the text that keeps it,
/// on frames `[from, to)`. Positive means the ayah is absent. Null when either sum is impossible.
pub fn absence_margin(frames: &PosteriorFrames, id_of: &dyn Fn(char) -> usize, ayahs: &[Vec<Vec<char>>], drop: i64, from: i64, to: i64) -> Option<f64> {
    if drop < 0 || drop >= ayahs.len() as i64 || to <= from {
        return None;
    }
    let read = hypothesis(ayahs, id_of);
    let kept: Vec<Vec<Vec<char>>> = ayahs.iter().enumerate().filter(|(i, _)| *i as i64 != drop).map(|(_, a)| a.clone()).collect();
    let skip = hypothesis(&kept, id_of);
    if read.ids.is_empty() || skip.ids.is_empty() {
        return None;
    }
    let read_nll = frames.nll(&read.ids, from, to, Some(&read.repeats), None);
    let skip_nll = frames.nll(&skip.ids, from, to, Some(&skip.repeats), None);
    // A read path the frames cannot carry at all still loses to a finite skip. Both impossible is no evidence.
    if !skip_nll.is_finite() {
        return if read_nll.is_finite() { Some(f64::NEG_INFINITY) } else { None };
    }
    if !read_nll.is_finite() {
        return Some(f64::INFINITY);
    }
    Some(read_nll - skip_nll)
}
