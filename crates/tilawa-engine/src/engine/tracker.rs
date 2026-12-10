//! Upstream `src/engine/tracker.ts`. **PARTIAL**: only the exported helpers the checker imports are ported here
//! (`MISFIT_MAX_COST`, `COMMIT_MIN_SEPARATION`, `COMMIT_SEPARATION_SCALE`, `commitMargin`, `IssueDropFit`,
//! `anchorFitCost`, `issueDropFit`, `insertionDropFit`; upstream lines ~377-457). The tracker itself (`createTracker`,
//! its options and the rest of the file) is ported later and will be added below, in upstream's order.

use super::fuzzy::{align_substring, AlignOptions, UNIT};
use crate::js;

/// Local recent cost above this, in plain edits per phoneme, is the misfit that starts a hold.
pub const MISFIT_MAX_COST: f64 = 0.35;
/// Commit separation, in plain edits: `max(COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE / n)`.
pub const COMMIT_MIN_SEPARATION: f64 = 1.0;
pub const COMMIT_SEPARATION_SCALE: f64 = 30.0;

/// The lock's commit margin for `n` observed phonemes, in plain edits. Pass [`COMMIT_MIN_SEPARATION`] and
/// [`COMMIT_SEPARATION_SCALE`] for upstream's defaults.
pub fn commit_margin(n: f64, min_separation: f64, separation_scale: f64) -> f64 {
    js::max(min_separation, separation_scale / js::max(1.0, n))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IssueDropFit {
    pub n: usize,
    /// Weighted cost per observed phoneme, in plain edits.
    pub unedited: f64,
    pub edited: f64,
    /// Plain edits by which the edited anchor beats the written one.
    pub gain: f64,
    /// [`commit_margin`] for this span.
    pub margin: f64,
    pub explains: bool,
}

/// Cost of aligning every heard phoneme to a substring of `reference`, starting at its first phoneme, in `UNIT`s.
/// The same weighted word costs as local tracking (`sub_cost`, `insertion_cost`, `deletion_cost`).
pub fn anchor_fit_cost(reference: &[char], heard: &[char]) -> Option<f64> {
    if reference.is_empty() || heard.is_empty() {
        return None;
    }
    let fit = align_substring(reference, 0, reference.len(), heard, |offset| offset == 0, &AlignOptions { conf: None, strict_start: true });
    fit.map(|f| f.cost)
}

/// Whether applying an issue's edit to the anchor text explains a misfit. `written` is the anchor from the issue
/// through the drop; `edited` is that text with the issue's own edit applied; `heard` is the phonemes between them.
/// The edited fit must beat the unedited fit by the commit margin and fall below the misfit cost. No new threshold.
/// Upstream's defaults: `max_cost` [`MISFIT_MAX_COST`], `min_separation` [`COMMIT_MIN_SEPARATION`],
/// `separation_scale` [`COMMIT_SEPARATION_SCALE`].
pub fn issue_drop_fit(written: &[char], edited: &[char], heard: &[char], max_cost: f64, min_separation: f64, separation_scale: f64) -> Option<IssueDropFit> {
    let unedited_cost = anchor_fit_cost(written, heard)?;
    let edited_cost = anchor_fit_cost(edited, heard)?;
    let n = heard.len();
    let gain = (unedited_cost - edited_cost) / UNIT;
    let margin = commit_margin(n as f64, min_separation, separation_scale);
    let unedited = unedited_cost / UNIT / n as f64;
    let edited_per = edited_cost / UNIT / n as f64;
    Some(IssueDropFit { n, unedited, edited: edited_per, gain, margin, explains: gain >= margin && edited_per < max_cost })
}

/// An added word's heard phones deleted, the phones after them kept. `heard` is the issue through the drop;
/// `kept` is `heard` without the inserted span. The margin is the commit margin of the full span, so a short
/// tail is not asked to clear the margin a longer one would. Same word costs as [`issue_drop_fit`], same defaults.
pub fn insertion_drop_fit(reference: &[char], heard: &[char], kept: &[char], max_cost: f64, min_separation: f64, separation_scale: f64) -> Option<IssueDropFit> {
    if reference.is_empty() || heard.is_empty() || kept.is_empty() {
        return None;
    }
    let unedited_cost = anchor_fit_cost(reference, heard)?;
    let edited_cost = anchor_fit_cost(reference, kept)?;
    let n = heard.len();
    let gain = (unedited_cost - edited_cost) / UNIT;
    let margin = commit_margin(n as f64, min_separation, separation_scale);
    let unedited = unedited_cost / UNIT / n as f64;
    let edited_per = edited_cost / UNIT / n as f64;
    Some(IssueDropFit { n, unedited, edited: edited_per, gain, margin, explains: gain >= margin && edited_per < max_cost })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn margin_is_wide_for_short_spans() {
        assert_eq!(commit_margin(0.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 30.0);
        assert_eq!(commit_margin(10.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 3.0);
        assert_eq!(commit_margin(100.0, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), 1.0);
    }

    #[test]
    fn an_edit_that_explains_the_heard_text_is_found() {
        // Margin is 1 plain edit from 30 heard phonemes on; one dropped phoneme is one edit.
        let base = "بتثجحخدذرزسشصضطظعغفقكلمنهوي".repeat(2);
        let written = c(&base);
        let heard: Vec<char> = written.iter().enumerate().filter(|&(i, _)| i != 5).map(|(_, &x)| x).collect();
        let edited = heard.clone();
        let fit = issue_drop_fit(&written, &edited, &heard, MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE).unwrap();
        assert!(fit.explains, "{fit:?}");
        assert_eq!(fit.edited, 0.0);
        assert!(anchor_fit_cost(&[], &heard).is_none());
        assert!(insertion_drop_fit(&written, &heard, &[], MISFIT_MAX_COST, 1.0, 30.0).is_none());
    }
}
