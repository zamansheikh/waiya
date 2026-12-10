//! Upstream `src/engine/align.ts`: unit-cost Levenshtein alignment.
//!
//! Phoneme strings are `&[char]`: every phoneme is one UTF-16 unit upstream (all in the BMP), so a JS string index is
//! a `char` index (docs/PORTING.md).

use serde::{Deserialize, Serialize};

/// One step of an alignment. Serialized as upstream's `AlignmentOp`: `{ "op": "match", "ref": "ب", "refAt": 0, "obsAt": 0 }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum AlignmentOp {
    Match {
        #[serde(rename = "ref")]
        ref_: char,
        ref_at: usize,
        obs_at: usize,
    },
    Sub {
        #[serde(rename = "ref")]
        ref_: char,
        obs: char,
        ref_at: usize,
        obs_at: usize,
    },
    Del {
        #[serde(rename = "ref")]
        ref_: char,
        ref_at: usize,
    },
    Ins {
        obs: char,
        obs_at: usize,
    },
}

impl AlignmentOp {
    /// Upstream's `op.op !== "match"`.
    pub fn is_edit(&self) -> bool {
        !matches!(self, AlignmentOp::Match { .. })
    }
}

/// Unit-cost Levenshtein alignment of observed phonemes against a reference span.
pub fn align(ref_: &[char], obs: &[char]) -> Vec<AlignmentOp> {
    let n = ref_.len();
    let m = obs.len();
    let mut d = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in 0..=n {
        d[at(i, 0)] = i as u32;
    }
    for j in 0..=m {
        d[at(0, j)] = j as u32;
    }
    for i in 1..=n {
        for j in 1..=m {
            let diag = d[at(i - 1, j - 1)] + if ref_[i - 1] == obs[j - 1] { 0 } else { 1 };
            d[at(i, j)] = diag.min(d[at(i - 1, j)] + 1).min(d[at(i, j - 1)] + 1);
        }
    }
    let mut ops: Vec<AlignmentOp> = Vec::new();
    let mut i = n;
    let mut j = m;
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && d[at(i, j)] == d[at(i - 1, j - 1)] + if ref_[i - 1] == obs[j - 1] { 0 } else { 1 } {
            ops.push(if ref_[i - 1] == obs[j - 1] {
                AlignmentOp::Match { ref_: ref_[i - 1], ref_at: i - 1, obs_at: j - 1 }
            } else {
                AlignmentOp::Sub { ref_: ref_[i - 1], obs: obs[j - 1], ref_at: i - 1, obs_at: j - 1 }
            });
            i -= 1;
            j -= 1;
        } else if i > 0 && d[at(i, j)] == d[at(i - 1, j)] + 1 {
            ops.push(AlignmentOp::Del { ref_: ref_[i - 1], ref_at: i - 1 });
            i -= 1;
        } else {
            ops.push(AlignmentOp::Ins { obs: obs[j - 1], obs_at: j - 1 });
            j -= 1;
        }
    }
    ops.reverse();
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn identical_strings_are_all_matches() {
        let ops = align(&c("abc"), &c("abc"));
        assert_eq!(ops.len(), 3);
        assert!(ops.iter().all(|o| !o.is_edit()));
    }

    #[test]
    fn empty_sides() {
        assert!(align(&[], &[]).is_empty());
        assert_eq!(align(&c("ab"), &[]).len(), 2);
        assert!(matches!(align(&[], &c("a"))[0], AlignmentOp::Ins { obs: 'a', obs_at: 0 }));
    }

    #[test]
    fn serializes_like_upstream() {
        let v = serde_json::to_value(align(&c("ab"), &c("ac"))).unwrap();
        assert_eq!(v[0], serde_json::json!({"op": "match", "ref": "a", "refAt": 0, "obsAt": 0}));
        assert_eq!(v[1], serde_json::json!({"op": "sub", "ref": "b", "obs": "c", "refAt": 1, "obsAt": 1}));
    }
}
