//! Upstream `src/engine/pronunciation.ts`: Pronunciation Mode scorers. Each takes evidence the checker already holds
//! over one aligned site and returns a judgment, or `None` when the site reads as written. A judgment is `confirmed`
//! only on reliable frames (`conf`); on doubtful ones it ends `uncertain`. The thresholds are starting points for
//! calibration on the dev suites.
//!
//! Strings: `SlipInput::expected` / `heard` are `&str` (phoneme text); judgments carry `String`s.

use std::collections::HashMap;

use super::duration::{DurationKind, DurationRatio};
use super::events::PronunciationErrorClass;
use super::multihead::HeadFrames;
use crate::js;

/// `{ min, max }` harakat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HarakatBand {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Default)]
pub struct PronunciationConfig {
    /// Subset of pronunciation error classes to report; when `None`, all pronunciation classes are checked.
    pub classes: Option<Vec<PronunciationErrorClass>>,
    /// Mean `conf` (decoder confidence without the head) below which a found error ends `uncertain`. Default 0.75.
    pub min_conf: Option<f64>,
    /// Fused LLR, nats, by which the heard sound must beat the written one. Default 5.
    pub slip_need: Option<f64>,
    /// `fused = alpha * LLR_final + (1 - alpha) * LLR_inter1`. Default 0.5.
    pub alpha: Option<f64>,
    /// The early head's own LLR must reach this share of `slipNeed`. Default 0.5.
    pub agree_share: Option<f64>,
    /// A madd under `min * maddShort` or over `max * maddLong` harakat. Default 0.55 / 1.9.
    pub madd_short: Option<f64>,
    pub madd_long: Option<f64>,
    /// Harakat per `ref-v3` madd class, overriding [`MADD_HARAKAT`].
    pub madd_harakat: Option<HashMap<i64, HarakatBand>>,
    /// A shadda is dropped below this peak P(geminated) and this duration ratio together. Default 0.25 / 0.85.
    pub gem_prob_below: Option<f64>,
    pub gem_ratio_below: Option<f64>,
    /// A tajweed site is missed below this active-window probability of its expected class. Default 0.2.
    pub articulatory_below: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PronunciationState {
    Confirmed,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PronunciationJudgment {
    pub error_class: PronunciationErrorClass,
    pub state: PronunciationState,
    /// Channel reliability over the site: mean `conf`, 0 when unknown.
    pub confidence: f64,
    /// Evidence strength: fused LLR (nats), harakat ratio, or 1 - P(expected class).
    pub score: f64,
    pub expected: Option<String>,
    pub observed: Option<String>,
}

/// Sounds learners confuse, by articulation point: any two of one group heard for each other is its class.
pub const MAKHARIJ_TABLE: [(&str, PronunciationErrorClass); 9] = [
    ("قك", PronunciationErrorClass::ConsonantQafKaf),
    ("صس", PronunciationErrorClass::ConsonantSadSin),
    ("ضد", PronunciationErrorClass::ConsonantDadDal),
    ("طت", PronunciationErrorClass::ConsonantTaTa),
    ("حه", PronunciationErrorClass::ConsonantHHa),
    ("عء", PronunciationErrorClass::ConsonantAinHamza),
    ("ذزد", PronunciationErrorClass::ConsonantDhalZay),
    ("ثست", PronunciationErrorClass::ConsonantThaSin),
    ("aiu", PronunciationErrorClass::ShortVowel),
];

/// The class of hearing `heard` for `expected`; `None` for a pair outside the table. Upstream builds a `Map` over the
/// table where a later group overrides an earlier one for the same pair; so does the last match here.
pub fn confusion_class(expected: char, heard: char) -> Option<PronunciationErrorClass> {
    let mut found = None;
    for (sounds, class) in MAKHARIJ_TABLE {
        if expected != heard && sounds.contains(expected) && sounds.contains(heard) {
            found = Some(class);
        }
    }
    found
}

/// One `MADD_HARAKAT` entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaddHarakat {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
}

/// Hafs 'an 'Asim (ash-Shatibiyyah) lengths, in harakat, per `ref-v3` `aux_schema.madd` class.
pub const MADD_HARAKAT: [(i64, MaddHarakat); 7] = [
    (1, MaddHarakat { name: "tabii", min: 2.0, max: 2.0 }),
    (2, MaddHarakat { name: "munfasil", min: 4.0, max: 5.0 }),
    (3, MaddHarakat { name: "muttasil", min: 4.0, max: 5.0 }),
    (4, MaddHarakat { name: "lazim", min: 6.0, max: 6.0 }),
    (5, MaddHarakat { name: "aarid", min: 2.0, max: 6.0 }),
    (6, MaddHarakat { name: "leen", min: 2.0, max: 6.0 }),
    (7, MaddHarakat { name: "muttasil_waqf", min: 4.0, max: 6.0 }),
];

/// `MADD_HARAKAT[class]`.
pub fn madd_harakat(class: i64) -> Option<MaddHarakat> {
    MADD_HARAKAT.iter().find(|(c, _)| *c == class).map(|(_, h)| *h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArticulatoryHead {
    Tafkheem,
    Ghunna,
    Qalqalah,
}

impl ArticulatoryHead {
    fn error_class(self) -> PronunciationErrorClass {
        match self {
            ArticulatoryHead::Tafkheem => PronunciationErrorClass::Tafkheem,
            ArticulatoryHead::Ghunna => PronunciationErrorClass::Ghunna,
            ArticulatoryHead::Qalqalah => PronunciationErrorClass::Qalqalah,
        }
    }
}

/// `ref-v3` `aux_schema` class names, by head, in the heads' class order.
pub fn articulatory_classes(head: ArticulatoryHead) -> [&'static str; 3] {
    match head {
        ArticulatoryHead::Tafkheem => ["moraqaq", "low_mofakham", "mofakham"],
        ArticulatoryHead::Ghunna => ["none", "nasal", "held"],
        ArticulatoryHead::Qalqalah => ["none", "sughra", "kubra"],
    }
}

fn state(conf: Option<f64>, cfg: &PronunciationConfig) -> PronunciationState {
    if conf.is_some_and(|c| c >= cfg.min_conf.unwrap_or(0.75)) {
        PronunciationState::Confirmed
    } else {
        PronunciationState::Uncertain
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SlipInput<'a> {
    /// Written and heard phonemes of one aligned word.
    pub expected: &'a str,
    pub heard: &'a str,
    /// `nll(expected) - nll(heard)` over the word's frames, on the final and early heads (`None` without one).
    pub llr_final: f64,
    pub llr_inter1: Option<f64>,
    pub conf: Option<f64>,
}

/// One consonant heard as its confusable neighbour, or one short vowel as another. Confirmed only when both heads
/// prefer the heard sound by `slipNeed` (fused) and the early head carries its share, on reliable frames.
pub fn score_phoneme_slip(input: &SlipInput<'_>, cfg: &PronunciationConfig) -> Option<PronunciationJudgment> {
    let expected: Vec<char> = input.expected.chars().collect();
    let heard: Vec<char> = input.heard.chars().collect();
    if expected.len() != heard.len() {
        return None;
    }
    let at: Vec<usize> = (0..expected.len()).filter(|&i| expected[i] != heard[i]).collect();
    if at.len() != 1 {
        return None;
    }
    let error_class = confusion_class(expected[at[0]], heard[at[0]])?;
    let alpha = cfg.alpha.unwrap_or(0.5);
    let need = cfg.slip_need.unwrap_or(5.0);
    let inter1 = input.llr_inter1.filter(|v| v.is_finite());
    let fused = match inter1 {
        None => input.llr_final,
        Some(i) => alpha * input.llr_final + (1.0 - alpha) * i,
    };
    // The written word fits the frames at least as well: the decode slipped, not the reciter.
    #[allow(clippy::neg_cmp_op_on_partial_ord)] // NaN must return None, as `!(fused > 0)` does upstream
    let not_positive = !(fused > 0.0);
    if not_positive {
        return None;
    }
    let clears = fused >= need && inter1.is_none_or(|i| i >= cfg.agree_share.unwrap_or(0.5) * need);
    Some(PronunciationJudgment {
        error_class,
        state: if clears { state(input.conf, cfg) } else { PronunciationState::Uncertain },
        confidence: input.conf.unwrap_or(0.0),
        score: fused,
        expected: Some(input.expected.to_string()),
        observed: Some(input.heard.to_string()),
    })
}

/// A delayed duration ratio against its rule. A madd outside its class's harakat band is `madd_natural`; a written
/// shadda that the `gem` head and the consonant's length both miss is `missing_shadda`. A gem site without the `gem`
/// head is not judged.
pub fn score_duration_slip(r: &DurationRatio, conf: Option<f64>, cfg: &PronunciationConfig) -> Option<PronunciationJudgment> {
    if r.kind == DurationKind::Madd {
        let band = r.madd_class.and_then(|c| {
            cfg.madd_harakat
                .as_ref()
                .and_then(|m| m.get(&c).copied())
                .or_else(|| madd_harakat(c).map(|h| HarakatBand { min: h.min, max: h.max }))
        })?;
        let off = r.ratio < band.min * cfg.madd_short.unwrap_or(0.55) || r.ratio > band.max * cfg.madd_long.unwrap_or(1.9);
        return if off {
            Some(PronunciationJudgment {
                error_class: PronunciationErrorClass::MaddNatural,
                state: state(conf, cfg),
                confidence: conf.unwrap_or(0.0),
                score: r.ratio,
                expected: None,
                observed: None,
            })
        } else {
            None
        };
    }
    if r.kind == DurationKind::Gem {
        if let Some(gem_prob) = r.gem_prob {
            let dropped = gem_prob < cfg.gem_prob_below.unwrap_or(0.25) && r.ratio < cfg.gem_ratio_below.unwrap_or(0.85);
            return if dropped {
                Some(PronunciationJudgment {
                    error_class: PronunciationErrorClass::MissingShadda,
                    state: state(conf, cfg),
                    confidence: conf.unwrap_or(0.0),
                    score: 1.0 - gem_prob,
                    expected: None,
                    observed: None,
                })
            } else {
                None
            };
        }
    }
    None
}

/// A tajweed site (`expected` is its `ref-v3` aux class) over the 20 ms frames `[from20, to20)`: uses the peak
/// probability of the expected class across the span's speech-active frames so trailing vowel/pause frames before the
/// next phoneme do not dilute a real articulation. `None` when a row is missing.
pub fn score_articulatory_site(
    heads: &HeadFrames,
    head: ArticulatoryHead,
    expected: usize,
    from20: i64,
    to20: i64,
    cfg: &PronunciationConfig,
) -> Option<PronunciationJudgment> {
    if to20 <= from20 {
        return None;
    }
    let at = |f: i64| match head {
        ArticulatoryHead::Tafkheem => heads.tafkheem_at(f),
        ArticulatoryHead::Ghunna => heads.ghunna_at(f),
        ArticulatoryHead::Qalqalah => heads.qalqalah_at(f),
    };
    let mut mean = [0.0f64; 3];
    let mut active = 0usize;
    let mut peak = 0.0f64;
    let mut f = from20;
    while f < to20 {
        let row = at(f)?;
        if let Some(ss) = heads.speech_state_at(f) {
            if f64::from(ss[0]) >= 0.6 && active > 0 {
                break;
            }
        }
        active += 1;
        // `row[expected]` past the row is `undefined` upstream; the comparison is false.
        if let Some(&p) = row.get(expected) {
            if f64::from(p) > peak {
                peak = f64::from(p);
            }
        }
        for i in 0..3 {
            mean[i] += f64::from(row[i]);
        }
        f += 1;
    }
    if active == 0 {
        return None;
    }
    for m in mean.iter_mut() {
        *m /= active as f64;
    }
    // When `expected > 0`, any graded articulation of the trait (e.g. `low_mofakham` on a `mofakham` site) also counts
    // toward active evidence unless we are judging a `none` site (`expected === 0`).
    if peak >= cfg.articulatory_below.unwrap_or(0.2) {
        return None;
    }
    // `mean.indexOf(Math.max(...mean))`: -1 (no match) if a NaN got in.
    let top = js::max(js::max(mean[0], mean[1]), mean[2]);
    let heard = mean.iter().position(|&m| m == top);
    let conf = heads.stats(from20 >> 1, (to20 + 1) >> 1).conf_mean;
    let names = articulatory_classes(head);
    Some(PronunciationJudgment {
        error_class: head.error_class(),
        state: state(conf, cfg),
        confidence: conf.unwrap_or(0.0),
        score: 1.0 - peak,
        expected: names.get(expected).map(|s| s.to_string()),
        observed: heard.map(|h| names[h].to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confusion_pairs() {
        assert_eq!(confusion_class('ق', 'ك'), Some(PronunciationErrorClass::ConsonantQafKaf));
        assert_eq!(confusion_class('a', 'u'), Some(PronunciationErrorClass::ShortVowel));
        assert_eq!(confusion_class('ق', 'س'), None);
        assert_eq!(confusion_class('ق', 'ق'), None);
    }

    #[test]
    fn slip_needs_a_margin_and_reliable_frames() {
        let cfg = PronunciationConfig::default();
        let input = SlipInput { expected: "سقط", heard: "سكط", llr_final: 8.0, llr_inter1: Some(4.0), conf: Some(0.9) };
        let j = score_phoneme_slip(&input, &cfg).unwrap();
        assert_eq!(j.state, PronunciationState::Confirmed);
        assert_eq!(j.score, 6.0);
        let weak = SlipInput { llr_final: 2.0, llr_inter1: None, ..input };
        assert_eq!(score_phoneme_slip(&weak, &cfg).unwrap().state, PronunciationState::Uncertain);
        let written = SlipInput { llr_final: -1.0, llr_inter1: None, ..input };
        assert!(score_phoneme_slip(&written, &cfg).is_none());
    }

    #[test]
    fn madd_outside_its_band() {
        let r = DurationRatio {
            kind: DurationKind::Madd,
            ref_: 0,
            token: 1,
            from: 0,
            to: 4,
            madd_class: Some(1),
            frames: 1.0,
            ratio: 0.5,
            gem_prob: None,
        };
        let cfg = PronunciationConfig::default();
        assert_eq!(score_duration_slip(&r, Some(0.9), &cfg).unwrap().error_class, PronunciationErrorClass::MaddNatural);
        assert!(score_duration_slip(&DurationRatio { ratio: 2.0, ..r }, Some(0.9), &cfg).is_none());
    }
}
