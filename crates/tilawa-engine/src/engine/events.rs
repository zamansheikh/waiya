//! Upstream `src/engine/events.ts`: the events the engine emits.
//!
//! Serde follows upstream's JSON (docs/PORTING.md): camelCase fields; `T | null` is `Option<T>` written as `null`;
//! `field?: T` is `Option<T>` left out when `None`. The `type` tag lives on [`EngineEvent`], not on the three event
//! structs: wrap with `EngineEvent::Position(event)` etc. to get `{ "type": "position", ... }`. `v` is a field of each
//! struct, always [`EVENT_SCHEMA_VERSION`].
//!
//! `CapabilityEvent` here is the research one (`events.ts`); `src/session.ts` extends it with `tier`, `backend`,
//! `modelRelease` and `modelSha256`, which the session port adds.

use serde::{Deserialize, Serialize};

use super::align::AlignmentOp;

pub const EVENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WordRef {
    pub surah: u32,
    pub ayah: u32,
    pub word: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WordSpan {
    pub start: WordRef,
    pub end: WordRef,
}

/// `prefix?: "basmala"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Prefix {
    Basmala,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionCandidate {
    /// The most recently recited word.
    pub word: WordRef,
    /// Words covered by the evidence so far; may cross ayahs.
    pub span: WordSpan,
    pub confidence: f64,
    /// Weighted alignment cost per observed phoneme, used only for ranking. 0 is an exact match.
    pub cost: f64,
    /// Unweighted phoneme error rate against the matched span, from the same alignment path.
    pub per: f64,
    /// Set when a leading basmala was recited before the span; it is excluded from `span` and `per`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<Prefix>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackerState {
    Acquiring,
    Locked,
    Ambiguous,
    Lost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceCandidate {
    pub span: WordSpan,
    /// Half-open phoneme range in the reference index.
    pub offset: usize,
    pub length: usize,
    pub votes: f64,
    pub cost: f64,
    pub per: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackerTransition {
    pub from: Option<TrackerState>,
    pub to: TrackerState,
}

/// The top fitting candidate's confidence terms. `confidence = fit * separation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceDecision {
    pub fit: f64,
    pub separation: f64,
    pub lead_edits: f64,
    pub required_edits: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackerTrace {
    pub shortlist: Vec<TraceCandidate>,
    pub transition: TrackerTransition,
    /// Alignment of the observed phonemes against the top candidate; null without a candidate.
    pub path: Option<Vec<AlignmentOp>>,
    /// The top fitting candidate's confidence terms; null when nothing fits. `confidence = fit * separation`.
    pub decision: Option<TraceDecision>,
}

/// `hold?: "start"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hold {
    Start,
}

/// A slot-differing parallel span resolved. `from` and `to` are the member span starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relocated {
    pub from: WordRef,
    pub to: WordRef,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionEvent {
    pub v: u32,
    pub time_ms: f64,
    pub reference_version: String,
    pub expected: Option<WordRef>,
    /// Ranked best first; deduplicated so each entry is a distinct location.
    pub observed: Vec<PositionCandidate>,
    pub state: TrackerState,
    /// Set on the locked event that starts a misfit hold. An open issue stays open only when its own edit makes the
    /// heard words after it fit the anchor again; every other open issue ends `uncertain`, as on a lock drop. The
    /// checker's window stays so tokens heard after this are still judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    /// A slot-differing parallel span resolved. `from` and `to` are the member span starts. Equal means the
    /// continuation confirmed the locked copy, and held slot accusations are judged against it. Different means the
    /// heard word fit only the other member: the span is re-read against that copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relocated: Option<Relocated>,
    /// The session's first lock has not yet heard a word outside every slot-differing span. Slot accusations wait
    /// for the continuation. Absent once that word arrives, and on every later lock. (`spanHold?: true`: `Some(true)`
    /// or `None`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_hold: Option<bool>,
    /// Words shown earlier that the reader said as another place (`TrackerRefinements.declaredMove`): show them dark
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<Vec<WordRef>>,
    /// Present only when the tracker was created with `trace: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<TrackerTrace>,
    /// Tilawa-v2, while `ambiguous`: the competing hypotheses retained, best first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hypotheses: Option<Vec<PositionCandidate>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorizationErrorClass {
    WrongWord,
    OmittedWord,
    AddedWord,
    SkippedPassage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PronunciationErrorClass {
    ShortVowel,
    ConsonantHHa,
    ConsonantAinHamza,
    ConsonantSadSin,
    ConsonantDadDal,
    ConsonantTaTa,
    ConsonantQafKaf,
    ConsonantDhalZay,
    ConsonantThaSin,
    MissingShadda,
    MaddNatural,
    Tafkheem,
    Ghunna,
    Qalqalah,
}

/// `MemorizationErrorClass | PronunciationErrorClass`, flattened: the wire names are the same strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    WrongWord,
    OmittedWord,
    AddedWord,
    SkippedPassage,
    ShortVowel,
    ConsonantHHa,
    ConsonantAinHamza,
    ConsonantSadSin,
    ConsonantDadDal,
    ConsonantTaTa,
    ConsonantQafKaf,
    ConsonantDhalZay,
    ConsonantThaSin,
    MissingShadda,
    MaddNatural,
    Tafkheem,
    Ghunna,
    Qalqalah,
}

impl ErrorClass {
    /// Whether this is a `MemorizationErrorClass`.
    pub fn is_memorization(self) -> bool {
        matches!(self, Self::WrongWord | Self::OmittedWord | Self::AddedWord | Self::SkippedPassage)
    }
}

impl From<MemorizationErrorClass> for ErrorClass {
    fn from(c: MemorizationErrorClass) -> Self {
        match c {
            MemorizationErrorClass::WrongWord => Self::WrongWord,
            MemorizationErrorClass::OmittedWord => Self::OmittedWord,
            MemorizationErrorClass::AddedWord => Self::AddedWord,
            MemorizationErrorClass::SkippedPassage => Self::SkippedPassage,
        }
    }
}

impl From<PronunciationErrorClass> for ErrorClass {
    fn from(c: PronunciationErrorClass) -> Self {
        use PronunciationErrorClass as P;
        match c {
            P::ShortVowel => Self::ShortVowel,
            P::ConsonantHHa => Self::ConsonantHHa,
            P::ConsonantAinHamza => Self::ConsonantAinHamza,
            P::ConsonantSadSin => Self::ConsonantSadSin,
            P::ConsonantDadDal => Self::ConsonantDadDal,
            P::ConsonantTaTa => Self::ConsonantTaTa,
            P::ConsonantQafKaf => Self::ConsonantQafKaf,
            P::ConsonantDhalZay => Self::ConsonantDhalZay,
            P::ConsonantThaSin => Self::ConsonantThaSin,
            P::MissingShadda => Self::MissingShadda,
            P::MaddNatural => Self::MaddNatural,
            P::Tafkheem => Self::Tafkheem,
            P::Ghunna => Self::Ghunna,
            P::Qalqalah => Self::Qalqalah,
        }
    }
}

/// A mistake is `suspected` first, then ends in one of the other three, which are final: `confirmed`, `resolved` (the
/// reader corrected themselves, or a skip was recovered) or `uncertain` (too unclear to judge). A suspected mistake can
/// be sent `suspected` again with [`CheckerEvent::due`] before it ends.
///
/// `suspected` is not for display. It is the checker's working state: raised as soon as the alignment sees a possible
/// mistake and withdrawn (`resolved`, `uncertain`) as often as not, while the reciter reads on, corrects themselves or
/// moves, and the alignment window can raise one outside the passage. Show a mistake once it is `confirmed`, or once it
/// is `due` (an omission as a word still owed), taken down if it then ends `resolved` or `uncertain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckerState {
    Suspected,
    Confirmed,
    Resolved,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckerEvent {
    pub v: u32,
    pub id: String,
    pub time_ms: f64,
    pub state: CheckerState,
    pub error_class: ErrorClass,
    pub location: WordRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<String>,
    pub confidence: f64,
    /// Occurrence-aware checker (Tilawa-v2): which recitation of this word the decision belongs to, from 1. Absent
    /// unless the checker tracks occurrences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<u32>,
    /// Set on a `suspected` omission (`omitted_word`, `skipped_passage`) in a declared passage once the reciter has read
    /// on past it (two words after it heard right, both begun after the suspicion; `refinements.omissionDue`). The same
    /// id was sent `suspected` before; confirmation still waits for the usual rule and the mistake can still end
    /// `resolved`. Provisional: an app may show it (as a word still owed) and must take it down when the same id ends
    /// `resolved` or `uncertain`. Absent on every other event. (`due?: true`: `Some(true)` or `None`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityEvent {
    pub v: u32,
    pub model_version: String,
    pub reference_version: String,
    pub supported: Vec<ErrorClass>,
    pub unsupported: Vec<ErrorClass>,
}

/// Upstream `EngineEvent` of `events.ts`, tagged by `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum EngineEvent {
    #[serde(rename = "position")]
    Position(PositionEvent),
    #[serde(rename = "checker")]
    Checker(CheckerEvent),
    #[serde(rename = "capabilities")]
    Capabilities(CapabilityEvent),
}
