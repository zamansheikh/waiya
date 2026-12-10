//! Upstream `src/engine/gating.ts`: Tilawa-v2 confirmation gating: dual-head LLR fusion and uncertainty-adaptive
//! margins.

use std::collections::HashMap;

use super::events::MemorizationErrorClass;
use super::multihead::FrameStats;
use crate::js;

/// `enabled?: boolean | "auto"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatingEnabled {
    On,
    Off,
    Auto,
}

/// A `{ clean, noisy }` pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CleanNoisy {
    pub clean: f64,
    pub noisy: f64,
}

/// Every field is optional upstream (`None` = `undefined`); see upstream for the defaults.
#[derive(Debug, Clone, Default)]
pub struct GatingConfig {
    /// `true` forces it on, `false` off. Default `"auto"`: on once the evidence carries `inter1`, `conf` or SNR.
    pub enabled: Option<GatingEnabled>,
    /// `fusedLLR = alpha * LLR_final + (1 - alpha) * LLR_inter1`, per error class. Without `inter1`, `LLR_final`.
    /// Defaults: 0.5 for substitutions (`wrong_word`), 0.8 for omissions (`omitted_word`, `skipped_passage`) and additions.
    pub alpha: Option<HashMap<MemorizationErrorClass, f64>>,
    /// Mean final-head entropy (nats). Default 0.5 / 1.5.
    pub entropy: Option<CleanNoisy>,
    /// Mean `conf` probability. Default 0.85 / 0.45.
    pub conf: Option<CleanNoisy>,
    /// Minimum `conf` over the span, same mapping. Default 0.6 / 0.15.
    pub conf_min: Option<CleanNoisy>,
    /// Local SNR (dB). Default 25 / 5.
    pub snr: Option<CleanNoisy>,
    /// For omissions and skips, use the quality of the span that contains the gap. Default on with ref-v3.
    pub absence_span_quality: Option<bool>,
    /// At full uncertainty the required margin is `need * (1 + marginGain)`. Default 1.
    pub margin_gain: Option<f64>,
    /// Above this uncertainty the early head must agree. Default 0.35 / 0.5.
    pub agree_above: Option<f64>,
    pub agree_share: Option<f64>,
    /// At or above this uncertainty nothing confirms: the event ends `uncertain`. Default 0.95.
    pub suppress_above: Option<f64>,
    /// `speech_state`: a short word's omission over a wide gap at least this `P(speech)` gets uncertainty 0.5 or more.
    /// Default 0.55.
    pub short_omission_speech_above: Option<f64>,
    /// Minimum gap duration (ms) before `shortOmissionSpeechAbove` applies. Default 160 ms.
    pub short_omission_min_gap_ms: Option<f64>,
    /// `speech_state`: at or above this mean `P(non_speech)` nothing confirms. Default 0.65.
    pub non_speech_suppress_above: Option<f64>,
}

/// Upstream `DEFAULT_ALPHA`, as a function of the class.
pub const DEFAULT_ALPHA: [(MemorizationErrorClass, f64); 4] = [
    (MemorizationErrorClass::WrongWord, 0.5),
    (MemorizationErrorClass::OmittedWord, 0.8),
    (MemorizationErrorClass::SkippedPassage, 0.8),
    (MemorizationErrorClass::AddedWord, 0.8),
];

/// `DEFAULT_ALPHA[cls]`.
pub fn default_alpha(cls: MemorizationErrorClass) -> f64 {
    DEFAULT_ALPHA.iter().find(|(c, _)| *c == cls).map(|(_, a)| *a).unwrap()
}

#[derive(Debug, Clone, Copy)]
pub struct GateInput {
    pub cls: MemorizationErrorClass,
    /// `nll(written) - nll(decoded)` on each head; inter1 `None` (null) when the model has no early head.
    pub llr_final: f64,
    pub llr_inter1: Option<f64>,
    /// The margin the static checker requires.
    pub need: f64,
    pub stats: FrameStats,
    /// The omitted words span at most 3 reference phonemes.
    pub short_word: Option<bool>,
    /// Gap duration (ms) between the surrounding heard phonemes for an omission; omitted in unit tests.
    pub gap_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateResult {
    pub pass: bool,
    pub fused: f64,
    pub required: f64,
    /// 0 = clean and confident, 1 = as unreliable as the config's `noisy` ends.
    pub uncertainty: f64,
    pub agree: bool,
}

/// 0 at `good`, 1 at `bad`, smoothstep between; either direction. Undefined input adds nothing.
fn ramp(x: Option<f64>, good: f64, bad: f64) -> f64 {
    let Some(x) = x else { return 0.0 };
    if !x.is_finite() || good == bad {
        return 0.0;
    }
    let t = js::min(1.0, js::max(0.0, (x - good) / (bad - good)));
    t * t * (3.0 - 2.0 * t)
}

pub fn uncertainty(stats: &FrameStats, cfg: &GatingConfig, cls: Option<MemorizationErrorClass>) -> f64 {
    let e = cfg.entropy.unwrap_or(CleanNoisy { clean: 0.5, noisy: 1.5 });
    let c = cfg.conf.unwrap_or(CleanNoisy { clean: 0.85, noisy: 0.45 });
    let s = cfg.snr.unwrap_or(CleanNoisy { clean: 25.0, noisy: 5.0 });
    let entropy = ramp(stats.entropy, e.clean, e.noisy);
    let mean = ramp(stats.conf_mean, c.clean, c.noisy);
    let snr = ramp(stats.snr, s.clean, s.noisy);
    if cfg.absence_span_quality.unwrap_or(false)
        && matches!(cls, Some(MemorizationErrorClass::OmittedWord | MemorizationErrorClass::SkippedPassage))
    {
        // A gap can include quiet frames by design. Mean confidence estimates channel quality over
        // the span, with SNR as a fallback when the model lacks that head.
        return js::max(entropy, if stats.conf_mean.is_some_and(f64::is_finite) { mean } else { snr });
    }
    let cm = cfg.conf_min.unwrap_or(CleanNoisy { clean: 0.6, noisy: 0.15 });
    let min = ramp(stats.conf_min, cm.clean, cm.noisy);
    1.0 - (1.0 - entropy) * (1.0 - mean) * (1.0 - min) * (1.0 - snr)
}

pub fn gate(input: &GateInput, cfg: &GatingConfig) -> GateResult {
    let alpha = cfg.alpha.as_ref().and_then(|m| m.get(&input.cls).copied()).unwrap_or_else(|| default_alpha(input.cls));
    let inter1 = input.llr_inter1.filter(|v| v.is_finite());
    let fused = match inter1 {
        Some(i) if input.llr_final.is_finite() => alpha * input.llr_final + (1.0 - alpha) * i,
        _ => input.llr_final,
    };
    let speech_mean = input.stats.speech_mean;
    let non_speech_mean = input.stats.non_speech_mean;
    let wide_gap = input.gap_ms.is_none_or(|g| g >= cfg.short_omission_min_gap_ms.unwrap_or(160.0));
    let spoken_gap = input.cls == MemorizationErrorClass::OmittedWord
        && input.short_word.unwrap_or(false)
        && wide_gap
        && speech_mean.is_some_and(|m| m >= cfg.short_omission_speech_above.unwrap_or(0.55));
    let u = if spoken_gap {
        js::max(uncertainty(&input.stats, cfg, Some(input.cls)), 0.5)
    } else {
        uncertainty(&input.stats, cfg, Some(input.cls))
    };
    let non_speech = non_speech_mean.is_some_and(|m| m >= cfg.non_speech_suppress_above.unwrap_or(0.65));
    let required = input.need * (1.0 + cfg.margin_gain.unwrap_or(1.0) * u);
    // Cross-head agreement is asked for only once the audio is doubtful, and only of a model that has the head.
    let agree = u <= cfg.agree_above.unwrap_or(0.35)
        || inter1.is_none_or(|i| i >= cfg.agree_share.unwrap_or(0.5) * input.need);
    let pass = !non_speech && u < cfg.suppress_above.unwrap_or(0.95) && fused >= required && agree;
    GateResult { pass, fused, required, uncertainty: u, agree }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(llr: f64) -> GateInput {
        GateInput {
            cls: MemorizationErrorClass::WrongWord,
            llr_final: llr,
            llr_inter1: None,
            need: 4.0,
            stats: FrameStats::default(),
            short_word: None,
            gap_ms: None,
        }
    }

    #[test]
    fn clean_stats_need_the_plain_margin() {
        let cfg = GatingConfig::default();
        let r = gate(&input(4.0), &cfg);
        assert!(r.pass);
        assert_eq!(r.uncertainty, 0.0);
        assert!(!gate(&input(3.9), &cfg).pass);
    }

    #[test]
    fn noisy_entropy_raises_the_margin() {
        let cfg = GatingConfig::default();
        let mut i = input(5.0);
        i.stats.entropy = Some(1.0);
        let r = gate(&i, &cfg);
        assert!((r.uncertainty - 0.5).abs() < 1e-12);
        assert!((r.required - 6.0).abs() < 1e-12);
        assert!(!r.pass);
    }
}
