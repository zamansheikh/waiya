//! Upstream `src/engine/parallel-phrases.ts`: attested parallel phrases (mutashabihat) with one differing interior word.

use indexmap::{IndexMap, IndexSet};

use super::reference::ReferenceIndex;

/// Nats by which an attested parallel phrase must beat the written phrase on the CTC forward sum.
/// Correct unspliced surah-37 recitations by four readers outside the lab held-out set, decoded with the
/// shipped listener, never preferred the parallel (175 phrases, worst −8.0 nats). On phone audio the same
/// contrast moves up: fully clean practice spans stay negative (worst −0.7), and the worst correct span
/// away from a planted mistake is +2.9. Four nats sits above that tail and below the planted swaps.
/// Not a per-edit cost. One switch, per phrase.
pub const PHRASE_SWITCH: f64 = 4.0;

/// Mean probability of the best non-blank token, on frames the blank does not own, below which the window is
/// not a heard phrase. A flat inventory sits near 0.02; 0.1 is a few times that.
pub const PHRASE_PEAK: f64 = 0.1;

/// Four words is the shortest phrase that still enters and leaves on a shared word around one interior difference.
const PHRASE: usize = 4;

/// Vowels, madd and marks. Everything else in the inventory is a consonant, including the tajweed variants
/// (ڇ ں ۾) the checker's plain consonant set does not list. A parallel that keeps the same consonants is a
/// vowel or waqf ending, which the phrase graph does not switch.
const MARKS: &str = "َُِ۪ۦۥاـؙۜ";

/// `/[ـً-ٰٟۖ-ۭ]/`.
fn is_diacritic(c: char) -> bool {
    matches!(c, '\u{640}' | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{6d6}'..='\u{6ed}')
}

/// Letter skeleton of a mushaf word: diacritics off, alef and alif maqsura folded.
pub fn letter_skeleton(word: &str) -> String {
    word.chars()
        .filter(|&c| !is_diacritic(c))
        .map(|c| match c {
            'ٱ' | 'أ' | 'إ' | 'آ' => 'ا',
            'ى' => 'ي',
            c => c,
        })
        .collect()
}

fn consonants(phonemes: &[char]) -> Vec<char> {
    phonemes.iter().copied().filter(|&c| !MARKS.contains(c)).collect()
}

/// One attested substitute for the written phrase: the shared words keep the phonemes written here, and the
/// interior word takes the phonemes of a parallel occurrence. No inserted or restarted speech, only that word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParallelPath {
    /// Word index of the phrase's first word.
    pub start: usize,
    /// Word index of the interior word that differs.
    pub word: usize,
    /// Phonemes of the four written words.
    pub written: Vec<char>,
    /// The same phrase with `word` replaced by the parallel word's phonemes.
    pub alt: Vec<char>,
    /// Phonemes of the parallel word alone.
    pub alt_word: Vec<char>,
}

/// Every 4-word mushaf phrase whose interior word has another attested completion, keyed by that word.
/// Longer phrases with one interior difference contain one of these: the three shared words are a subset.
/// Paths do not cross a surah. Built once per index.
pub fn parallel_paths(index: &ReferenceIndex) -> &IndexMap<usize, Vec<ParallelPath>> {
    index.parallel_cache.get_or_init(|| build(index))
}

fn build(index: &ReferenceIndex) -> IndexMap<usize, Vec<ParallelPath>> {
    let mut map: IndexMap<usize, Vec<ParallelPath>> = IndexMap::new();
    let text = &index.word_text;
    if text.len() != index.words.len() {
        return map;
    }
    let skel: Vec<String> = text.iter().map(|t| letter_skeleton(t)).collect();
    let phone: Vec<&[char]> = index.words.iter().map(|w| &index.phonemes[w.start..w.end]).collect();
    let mut groups: IndexMap<String, Vec<usize>> = IndexMap::new();
    let mut i = 0;
    while i + PHRASE <= index.words.len() {
        let here = i;
        i += 1;
        if index.words[here].surah != index.words[here + PHRASE - 1].surah {
            continue;
        }
        if phone[here..here + PHRASE].iter().any(|p| p.is_empty()) {
            continue;
        }
        for j in 1..PHRASE - 1 {
            let key = format!("{}\0{}\0|\0{}", j, skel[here..here + j].join("\0"), skel[here + j + 1..here + PHRASE].join("\0"));
            groups.entry(key).or_default().push(here);
        }
    }
    let mut seen: IndexSet<String> = IndexSet::new();
    for (key, starts) in &groups {
        let j: usize = key[..key.find('\0').unwrap()].parse().unwrap();
        let mut by: IndexMap<&str, IndexSet<&[char]>> = IndexMap::new();
        for &s in starts {
            by.entry(skel[s + j].as_str()).or_default().insert(phone[s + j]);
        }
        if by.len() < 2 {
            continue;
        }
        for &s in starts {
            let mine = consonants(phone[s + j]);
            let written: Vec<char> = phone[s..s + PHRASE].concat();
            for (k, forms) in &by {
                if *k == skel[s + j] {
                    continue;
                }
                for &alt_word in forms {
                    if consonants(alt_word) == mine || alt_word == phone[s + j] {
                        continue;
                    }
                    let id = format!("{}\0{}\0{}", s, j, alt_word.iter().collect::<String>());
                    if !seen.insert(id) {
                        continue;
                    }
                    let alt: Vec<char> = [phone[s..s + j].concat(), alt_word.to_vec(), phone[s + j + 1..s + PHRASE].concat()].concat();
                    let path = ParallelPath { start: s, word: s + j, written: written.clone(), alt, alt_word: alt_word.to_vec() };
                    map.entry(path.word).or_default().push(path);
                }
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_folds_alefs_and_drops_marks() {
        assert_eq!(letter_skeleton("ٱلْحَمْدُ"), "الحمد");
        assert_eq!(letter_skeleton("مُوسَىٰ"), "موسي");
    }

    #[test]
    fn marks_are_not_consonants() {
        assert_eq!(consonants(&"بَابُ".chars().collect::<Vec<_>>()), "بب".chars().collect::<Vec<_>>());
    }
}
