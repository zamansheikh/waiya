//! Upstream `src/engine/madd-drops.ts`: connected madd (munfasil) sites and their shorter parallel forms.
//!
//! Upstream caches the result per index in a `WeakMap`; here the checker builds it once.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use super::parallel_phrases::letter_skeleton;
use super::reference::ReferenceIndex;

/// Madd letters in the reference inventory. A run of these at a word end is the long vowel.
const MADD: [char; 6] = ['ا', 'ۦ', 'ۥ', 'A', 'I', 'U'];
const CONSONANTS: &str = "ءبتثجحخدذرزسشصضطظعغفقكلمنهوي";

pub fn is_madd_letter(p: char) -> bool {
    MADD.contains(&p)
}

fn trail(phonemes: &[char]) -> usize {
    let mut n = 0;
    while n < phonemes.len() && MADD.contains(&phonemes[phonemes.len() - 1 - n]) {
        n += 1;
    }
    n
}

/// Last consonant of the word once its final madd run is set aside. The duration of a connected madd is measured
/// from this consonant's onset to the next word's hamza. May be below `start` (upstream returns `start - 1`).
pub fn stem_consonant(phonemes: &[char], start: i64, end: i64) -> i64 {
    let mut i = end - 1;
    while i >= start && MADD.contains(&phonemes[i as usize]) {
        i -= 1;
    }
    while i >= start && !CONSONANTS.contains(phonemes[i as usize]) {
        i -= 1;
    }
    i
}

#[derive(Debug, Clone)]
pub struct MaddDrop {
    /// The hamza-initial word that follows.
    pub next: usize,
    /// Phonemes of the shorter word at the parallel ayah.
    pub alt: Vec<char>,
}

#[derive(Debug, Clone, Default)]
pub struct MaddSites {
    /// Word index to the hamza word after it. Connected madd munfasil, from the written phonemes.
    pub munfasil: HashMap<usize, usize>,
    /// Munfasil words whose final long vowel, dropped, is another mushaf word, and whose 4-word phrase with that
    /// word occurs at another ayah. The parallel word itself does not end in a madd: a second spelling of the same
    /// long vowel is not the shorter form.
    pub drops: HashMap<usize, MaddDrop>,
}

pub fn madd_sites(index: &ReferenceIndex) -> MaddSites {
    let text = &index.word_text;
    if text.is_empty() || text.len() != index.words.len() {
        return MaddSites::default();
    }
    let skel: Vec<String> = text.iter().map(|t| letter_skeleton(t)).collect();
    let phone: Vec<&[char]> = index.words.iter().map(|w| &index.phonemes[w.start..w.end]).collect();
    let attested: HashSet<&str> = skel.iter().map(|s| s.as_str()).collect();
    let mut grams: IndexMap<String, Vec<usize>> = IndexMap::new();
    let nw = index.words.len();
    let mut i = 0;
    while i + 4 <= nw {
        if index.words[i].surah == index.words[i + 3].surah {
            let key = skel[i..i + 4].join("\0");
            grams.entry(key).or_default().push(i);
        }
        i += 1;
    }
    let mut munfasil: HashMap<usize, usize> = HashMap::new();
    let mut drops: HashMap<usize, MaddDrop> = HashMap::new();
    for i in 0..nw.saturating_sub(1) {
        let ph = phone[i];
        if trail(ph) == 0 {
            continue;
        }
        let w = &index.words[i];
        let n = &index.words[i + 1];
        if n.surah != w.surah || n.ayah != w.ayah || phone[i + 1].first() != Some(&'ء') {
            continue;
        }
        munfasil.insert(i, i + 1);
        let sk = &skel[i];
        let Some(last) = sk.chars().last() else { continue };
        if !"اوي".contains(last) {
            continue;
        }
        let short: String = {
            let mut c: Vec<char> = sk.chars().collect();
            c.pop();
            c.into_iter().collect()
        };
        if short.is_empty() || !attested.contains(short.as_str()) {
            continue;
        }
        if i + 3 >= nw || index.words[i + 3].surah != w.surah {
            continue;
        }
        let mut parts: Vec<&str> = vec![short.as_str()];
        parts.extend(skel[i + 1..i + 4].iter().map(|s| s.as_str()));
        let key = parts.join("\0");
        let mut alt: Vec<char> = Vec::new();
        if let Some(list) = grams.get(&key) {
            for &j in list {
                let there = &index.words[j];
                if there.surah == w.surah && there.ayah == w.ayah {
                    continue;
                }
                let alt_ph = phone[j];
                if alt_ph.is_empty() || trail(alt_ph) > 0 {
                    continue;
                }
                alt = alt_ph.to_vec();
                break;
            }
        }
        if !alt.is_empty() {
            drops.insert(i, MaddDrop { next: i + 1, alt });
        }
    }
    MaddSites { munfasil, drops }
}
