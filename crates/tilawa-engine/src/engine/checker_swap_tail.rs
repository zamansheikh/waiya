//! Upstream `src/engine/checker-swap-tail.ts`: a split substitution that leaves an added-word tail.

use super::events::MemorizationErrorClass;

/// Upstream's `Span`: a half-open range of heard phonemes (indices into the checker's window; may be -1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub obs_from: i64,
    pub obs_to: i64,
}

/// Upstream's `Accusation`.
#[derive(Debug, Clone, Copy)]
pub struct Accusation {
    pub cls: MemorizationErrorClass,
    pub word: i64,
    pub last: i64,
    pub obs_from: i64,
    pub obs_to: i64,
    pub lexicon: bool,
}

/// The context upstream passes as an object of callbacks.
pub struct SwapTailContext<'a> {
    pub next_word: &'a dyn Fn(i64) -> i64,
    pub visits: &'a [Span],
    pub labelled_pause: &'a dyn Fn(i64) -> bool,
    pub heard: &'a dyn Fn(Span) -> String,
    /// `spellsWord(wi, heard)`: whether `heard` spells a whole other mushaf word (`surplusWord` is not null).
    pub spells_word: &'a dyn Fn(i64, &str) -> bool,
}

pub struct SwapTailUnion {
    pub obs_from: i64,
    pub obs_to: i64,
    pub observed: String,
}

/// A split substitution can leave an added-word tail across an ordinary inter-phone blank. Adjacency is
/// structural: no labelled pause or counting word visit between the accusations, and together they spell
/// one whole non-neighbour word. Spell-rule additions keep their independent accusation.
pub fn swap_tail_union(wrong: Option<&Accusation>, added: &Accusation, context: &SwapTailContext) -> Option<SwapTailUnion> {
    let wrong = wrong?;
    if wrong.cls != MemorizationErrorClass::WrongWord
        || added.cls != MemorizationErrorClass::AddedWord
        || added.lexicon
        || (context.next_word)(wrong.last) != added.word
        || wrong.obs_from < 0
        || wrong.obs_to <= wrong.obs_from
        || added.obs_to <= added.obs_from
        || wrong.obs_to > added.obs_from
    {
        return None;
    }
    if context.visits.iter().any(|v| v.obs_from < added.obs_from && v.obs_to > wrong.obs_to) {
        return None;
    }
    let mut k = wrong.obs_to - 1;
    while k < added.obs_from {
        if (context.labelled_pause)(k) {
            return None;
        }
        k += 1;
    }
    let span = Span { obs_from: wrong.obs_from, obs_to: added.obs_to };
    let observed = (context.heard)(span);
    if !(context.spells_word)(wrong.word, &observed) {
        return None;
    }
    Some(SwapTailUnion { obs_from: span.obs_from, obs_to: span.obs_to, observed })
}
