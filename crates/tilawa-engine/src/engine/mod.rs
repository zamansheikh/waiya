//! Upstream `src/engine/`: the recitation engine itself. Evidence (phonemes heard) goes in; the tracker says where the
//! reciter is and the checker says what they got wrong, as `events::EngineEvent`s. One module per upstream file, same
//! names in snake_case (docs/PORTING.md).

pub mod align;
pub mod ayah_ledger;
pub mod boundary_windows;
pub mod checker;
pub mod checker_lexical;
pub mod checker_swap_tail;
pub mod formula_slots;
pub mod madd_drops;
pub mod seam_excision;
pub mod seam_insertion;
pub mod ctc;
pub mod duration;
pub mod events;
pub mod evidence;
pub mod fuzzy;
pub mod gating;
pub mod gap_decode;
pub mod hypotheses;
pub mod listener_channel;
pub mod local;
pub mod multihead;
pub mod mushaf_marks;
pub mod noisy_channel;
pub mod parallel_phrases;
pub mod pronunciation;
pub mod reference;
pub mod slot_spans;
pub mod tracker;
