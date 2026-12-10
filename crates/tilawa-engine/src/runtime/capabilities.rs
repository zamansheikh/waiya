//! Upstream `src/runtime/capabilities.ts`.

use crate::engine::events::ErrorClass;

pub const MEMORIZATION_CLASSES: [ErrorClass; 4] =
    [ErrorClass::WrongWord, ErrorClass::OmittedWord, ErrorClass::AddedWord, ErrorClass::SkippedPassage];

pub const ALL_CLASSES: [ErrorClass; 15] = [
    ErrorClass::WrongWord,
    ErrorClass::OmittedWord,
    ErrorClass::AddedWord,
    ErrorClass::SkippedPassage,
    ErrorClass::ShortVowel,
    ErrorClass::ConsonantHHa,
    ErrorClass::ConsonantAinHamza,
    ErrorClass::ConsonantSadSin,
    ErrorClass::ConsonantDadDal,
    ErrorClass::ConsonantTaTa,
    ErrorClass::ConsonantQafKaf,
    ErrorClass::ConsonantDhalZay,
    ErrorClass::ConsonantThaSin,
    ErrorClass::MissingShadda,
    ErrorClass::MaddNatural,
];

/// Every class the model's metadata doesn't list as supported is `unsupported`, so v1 can ship memorization-only.
/// Returns `(supported, unsupported)`.
pub fn capabilities(supported: &[ErrorClass]) -> (Vec<ErrorClass>, Vec<ErrorClass>) {
    (
        ALL_CLASSES.iter().copied().filter(|c| supported.contains(c)).collect(),
        ALL_CLASSES.iter().copied().filter(|c| !supported.contains(c)).collect(),
    )
}
