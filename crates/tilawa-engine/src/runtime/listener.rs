//! The streaming phoneme listener: upstream `src/runtime/listener.ts`. Only its pure helpers are ported so far; the
//! listener itself is phase 1 (`docs/PLAN.md`).

use crate::js::math_round;

/// Upstream `round4`: four decimals, as the listener rounds confidences and posteriors.
pub fn round4(x: f64) -> f64 {
    math_round(x * 1e4) / 1e4
}

/// Upstream `topK`: the `k` best entries of a row of log-probabilities, best first, as `(index, probability)`.
///
/// Of equal values the earlier index comes first, as upstream's insertion keeps it. Upstream never calls it with
/// `k == 0` (it would throw there); this returns an empty list.
pub fn top_k(row: &[f32], k: usize) -> Vec<(usize, f64)> {
    let mut best: Vec<(usize, f64)> = Vec::with_capacity(k);
    if k == 0 {
        return best;
    }
    for (i, &v) in row.iter().enumerate() {
        // A Float32Array element read in JavaScript is an f64.
        let v = f64::from(v);
        if best.len() < k || v > best[best.len() - 1].1 {
            let mut j = if best.len() < k { best.len() } else { k - 1 };
            if best.len() < k {
                best.push((i, v));
            }
            while j > 0 && best[j - 1].1 < v {
                best[j] = best[j - 1];
                j -= 1;
            }
            best[j] = (i, v);
        }
    }
    best.into_iter().map(|(i, v)| (i, v.exp())).collect()
}

#[cfg(test)]
mod tests {
    use super::{round4, top_k};

    fn ln(p: f32) -> f32 {
        p.ln()
    }

    #[test]
    fn top_k_is_best_first_with_earlier_index_on_ties() {
        let got = top_k(&[ln(0.1), ln(0.5), ln(0.2), ln(0.5)], 2);
        assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), [1, 3]);
        assert!((got[0].1 - 0.5).abs() < 1e-6 && (got[1].1 - 0.5).abs() < 1e-6);
    }

    #[test]
    fn top_k_returns_the_whole_row_when_k_is_larger() {
        let got = top_k(&[ln(0.2), ln(0.7)], 5);
        assert_eq!(got.iter().map(|&(i, _)| i).collect::<Vec<_>>(), [1, 0]);
    }

    #[test]
    fn round4_keeps_four_decimals() {
        assert_eq!(round4(1.0 / 3.0), 0.3333);
        assert_eq!(round4(2.0 / 3.0), 0.6667);
        assert_eq!(round4(-0.000_05), -0.0);
    }
}
