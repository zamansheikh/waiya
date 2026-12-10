//! Upstream `src/engine/noisy-channel.ts`: the listener as a noisy channel over written phones.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::fuzzy::{collapse_held, deletion_cost, insertion_cost, sub_cost};

/// P(heard token | written phone) of the shipped listener, counted by [`accumulate_channel`] on
/// gold-excluded decodes under the shipped augmentation. Additive smoothing is the estimator, not a
/// fitted gate. A deletion is the written phone producing nothing. An insertion is a heard token
/// with no written phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelCounts {
    pub phones: Vec<char>,
    /// Substitution counts, row = written phone, column = heard token.
    pub sub: Vec<Vec<f64>>,
    /// Deletion counts per written phone.
    pub del: Vec<f64>,
    /// Insertion counts per heard token.
    pub ins: Vec<f64>,
    /// Written phones that were aligned (substitutions + deletions).
    pub n_written: f64,
    /// Highest log-odds by which a non-neighbour word beat the best competitor on a clean
    /// gold-excluded seam, under this span score. Unused by omission placement.
    pub cut: f64,
}

/// Laplace mass on each unseen edit. Part of the estimator, not a placement margin.
const ALPHA: f64 = 0.5;

#[derive(Debug, Clone)]
pub struct Channel {
    pub phones: Vec<char>,
    pub index: HashMap<char, usize>,
    /// log P(heard | written), including the match. Rows sum with `del` over the simplex.
    pub log_sub: Vec<Vec<f64>>,
    pub log_del: Vec<f64>,
    /// log probability of inserting this heard token, scaled per written phone.
    pub log_ins: Vec<f64>,
    pub cut: f64,
}

pub fn channel_from_counts(c: &ChannelCounts) -> Channel {
    let n = c.phones.len();
    let index: HashMap<char, usize> = c.phones.iter().enumerate().map(|(i, &p)| (p, i)).collect();
    let mut log_sub: Vec<Vec<f64>> = Vec::new();
    let mut log_del = vec![0.0; n];
    let empty: Vec<f64> = Vec::new();
    for w in 0..n {
        let mut total = c.del.get(w).copied().unwrap_or(0.0);
        let row_counts = c.sub.get(w).unwrap_or(&empty);
        for h in 0..n {
            total += row_counts.get(h).copied().unwrap_or(0.0);
        }
        let z = total + ALPHA * (n as f64 + 1.0);
        let mut row = vec![0.0; n];
        for h in 0..n {
            row[h] = ((row_counts.get(h).copied().unwrap_or(0.0) + ALPHA) / z).ln();
        }
        log_del[w] = ((c.del.get(w).copied().unwrap_or(0.0) + ALPHA) / z).ln();
        log_sub.push(row);
    }
    let mut log_ins = vec![0.0; n];
    let z_ins = crate::js::max(1.0, c.n_written) + ALPHA * n as f64;
    for h in 0..n {
        log_ins[h] = ((c.ins.get(h).copied().unwrap_or(0.0) + ALPHA) / z_ins).ln();
    }
    Channel { phones: c.phones.clone(), index, log_sub, log_del, log_ins, cut: c.cut }
}

const NEG: f64 = -1e9;

/// Viterbi log P(heard | written) under the channel.
pub fn span_log_p(heard: &[char], written: &[char], ch: &Channel) -> f64 {
    let n = heard.len();
    let m = written.len();
    let hi: Vec<Option<usize>> = heard.iter().map(|p| ch.index.get(p).copied()).collect();
    let wi: Vec<Option<usize>> = written.iter().map(|p| ch.index.get(p).copied()).collect();
    let w = m + 1;
    let mut dp = vec![NEG; (n + 1) * w];
    let at = |i: usize, j: usize| i * w + j;
    dp[0] = 0.0;
    let nphones = ch.phones.len() as f64;
    for i in 0..=n {
        for j in 0..=m {
            let cur = dp[at(i, j)];
            if cur <= NEG / 2.0 {
                continue;
            }
            if i < n {
                let add = match hi[i] {
                    None => (ALPHA / (ALPHA * nphones)).ln(),
                    Some(h) => ch.log_ins[h],
                };
                let to = at(i + 1, j);
                if cur + add > dp[to] {
                    dp[to] = cur + add;
                }
            }
            if j < m {
                let add = match wi[j] {
                    None => (ALPHA / (ALPHA * (nphones + 1.0))).ln(),
                    Some(wr) => ch.log_del[wr],
                };
                let to = at(i, j + 1);
                if cur + add > dp[to] {
                    dp[to] = cur + add;
                }
            }
            if i < n && j < m {
                let add = match (hi[i], wi[j]) {
                    (Some(h), Some(wr)) => ch.log_sub[wr][h],
                    _ => (ALPHA / (ALPHA * (nphones + 1.0))).ln(),
                };
                let to = at(i + 1, j + 1);
                if cur + add > dp[to] {
                    dp[to] = cur + add;
                }
            }
        }
    }
    dp[at(n, m)]
}

/// Count listener confusions along one minimum-cost alignment of a gold-excluded decode to its
/// canonical phones. Costs are the checker's existing edit costs, so the path is not fit here.
pub fn accumulate_channel(counts: &mut ChannelCounts, written_raw: &[char], heard_raw: &[char]) {
    let index: HashMap<char, usize> = counts.phones.iter().enumerate().map(|(i, &p)| (p, i)).collect();
    let written = collapse_held(written_raw);
    let heard = collapse_held(heard_raw);
    let n = written.len();
    let m = heard.len();
    let w = m + 1;
    let mut dp = vec![0.0f64; (n + 1) * w];
    let mut bt = vec![0u8; (n + 1) * w];
    let at = |i: usize, j: usize| i * w + j;
    for j in 1..=m {
        dp[j] = dp[j - 1] + insertion_cost(&[], 0, heard[j - 1], None);
        bt[j] = 1;
    }
    for i in 1..=n {
        dp[at(i, 0)] = dp[at(i - 1, 0)] + deletion_cost(&written, i - 1);
        bt[at(i, 0)] = 2;
        for j in 1..=m {
            let sub = dp[at(i - 1, j - 1)] + sub_cost(written[i - 1], heard[j - 1]);
            let ins = dp[at(i, j - 1)] + insertion_cost(&written, i, heard[j - 1], None);
            let del = dp[at(i - 1, j)] + deletion_cost(&written, i - 1);
            let mut best = sub;
            let mut how = 0u8;
            if ins < best {
                best = ins;
                how = 1;
            }
            if del < best {
                best = del;
                how = 2;
            }
            dp[at(i, j)] = best;
            bt[at(i, j)] = how;
        }
    }
    let mut i = n;
    let mut j = m;
    while i > 0 || j > 0 {
        let how = bt[at(i, j)];
        if how == 0 && i > 0 && j > 0 {
            let wr = index.get(&written[i - 1]).copied();
            let h = index.get(&heard[j - 1]).copied();
            if let (Some(wr), Some(h)) = (wr, h) {
                counts.sub[wr][h] += 1.0;
            }
            if wr.is_some() {
                counts.n_written += 1.0;
            }
            i -= 1;
            j -= 1;
        } else if how == 1 && j > 0 {
            if let Some(h) = index.get(&heard[j - 1]).copied() {
                counts.ins[h] += 1.0;
            }
            j -= 1;
        } else if i > 0 {
            if let Some(wr) = index.get(&written[i - 1]).copied() {
                counts.del[wr] += 1.0;
                counts.n_written += 1.0;
            }
            i -= 1;
        } else {
            break;
        }
    }
}

/// `cut` defaults to 0 upstream.
pub fn empty_counts(phones: &[char], cut: Option<f64>) -> ChannelCounts {
    let n = phones.len();
    ChannelCounts { phones: phones.to_vec(), sub: vec![vec![0.0; n]; n], del: vec![0.0; n], ins: vec![0.0; n], n_written: 0.0, cut: cut.unwrap_or(0.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulated_counts_give_a_channel_that_prefers_the_written_phones() {
        let phones: Vec<char> = "بتثا".chars().collect();
        let mut counts = empty_counts(&phones, None);
        for _ in 0..50 {
            accumulate_channel(&mut counts, &"بتث".chars().collect::<Vec<_>>(), &"بتث".chars().collect::<Vec<_>>());
        }
        assert_eq!(counts.n_written, 150.0);
        let ch = channel_from_counts(&counts);
        let same = span_log_p(&"بت".chars().collect::<Vec<_>>(), &"بت".chars().collect::<Vec<_>>(), &ch);
        let other = span_log_p(&"بث".chars().collect::<Vec<_>>(), &"بت".chars().collect::<Vec<_>>(), &ch);
        assert!(same > other);
    }

    #[test]
    fn the_shipped_listener_channel_parses() {
        let c = &*super::super::listener_channel::LISTENER_CHANNEL;
        assert_eq!(c.phones.len(), 42);
        assert_eq!(c.sub.len(), 42);
    }
}
