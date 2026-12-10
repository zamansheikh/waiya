//! Upstream `src/engine/formula-slots.ts`: pausal fillers of an ayah's final word after an identical two-word lead.
//!
//! Upstream caches the result per index in a `WeakMap`; here the checker builds it once.

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};

use super::parallel_phrases::letter_skeleton;
use super::reference::ReferenceIndex;

/// Pausal fillers of an ayah's final word after the identical two-word lead. The ayah boundary closes
/// the choice. Phones come from final occurrences, where the reference already has the pausal ending.
/// Mid-ayah words and indexes without mushaf text have no slots.
pub fn formula_slots(index: &ReferenceIndex) -> HashMap<usize, Vec<Vec<char>>> {
    let mut slots: HashMap<usize, Vec<Vec<char>>> = HashMap::new();
    let text = &index.word_text;
    if text.is_empty() || text.len() != index.words.len() {
        return slots;
    }
    let skel: Vec<String> = text.iter().map(|t| letter_skeleton(t)).collect();
    let mut groups: IndexMap<String, Vec<usize>> = IndexMap::new();
    for i in 2..index.words.len() {
        let word = &index.words[i];
        let next = index.words.get(i + 1);
        let lead = &index.words[i - 2];
        if next.is_some_and(|n| n.surah == word.surah && n.ayah == word.ayah) {
            continue;
        }
        if lead.surah != word.surah || lead.ayah != word.ayah {
            continue;
        }
        if index.words[i - 2..i + 1].iter().any(|w| w.start == w.end) {
            continue;
        }
        let key = skel[i - 2..i].join("\0");
        groups.entry(key).or_default().push(i);
    }
    for group in groups.values() {
        for &i in group {
            let mut forms: IndexSet<Vec<char>> = IndexSet::new();
            for &j in group {
                if skel[i] == skel[j] {
                    continue;
                }
                let w = &index.words[j];
                forms.insert(index.phonemes[w.start..w.end].to_vec());
            }
            if !forms.is_empty() {
                slots.insert(i, forms.into_iter().collect());
            }
        }
    }
    slots
}
