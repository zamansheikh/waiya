//! Upstream `src/engine/reference.ts`: the reference text as phonemes, and the index over it.
//!
//! Only the `ref-v3` asset (`tilawa-atomic-v3`) is loaded; upstream's `ref-v2` loader (`ReferenceAsset`,
//! `plainOnset`) belongs to the v1/v2 model sets, which this port leaves out (docs/PORTING.md). Because of that the
//! optional `ReferenceIndex` members that only hand-built or v2 indexes lack (`wordForms`, `wordText`, `waqfForms`,
//! ...) are always present here.
//!
//! Phoneme strings are `Vec<char>` / `&[char]`: one `char` per phoneme, one UTF-16 unit upstream, so every offset in
//! `ReferenceWord` and `ReferenceIndex::word_at` is the same number as upstream's. The loader refuses an asset with a
//! phoneme outside the BMP, where that would stop being true.

use std::sync::{Arc, OnceLock};

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use super::events::WordRef;
use super::parallel_phrases::ParallelPath;

/// Per-token factorized metadata in `ref-v3`, one digit per character of `p`. See the asset's `aux_schema`.
/// The digits are ASCII, so a byte index is a character index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuxStrings {
    pub gem: String,
    pub madd: String,
    pub tafkheem: String,
    pub ghunna: String,
    pub qalqalah: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryV3 {
    pub id: String,
    pub size: usize,
    pub compact_tokens: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocab: Option<Vec<VocabEntry>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VocabEntry {
    pub id: usize,
    pub symbol: String,
    pub char: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetAyah {
    pub s: u32,
    pub a: u32,
    pub w: Vec<String>,
    pub p: String,
    pub o: Vec<usize>,
    pub iso: Vec<Vec<String>>,
    pub waqf: Vec<Vec<String>>,
    pub wm: Vec<i64>,
    pub we: String,
    pub aux: AuxStrings,
}

/// `ref-v3` (`tilawa-atomic-v3`): 38 atomic CTC ids, `1 = "|"` between the words of `p`, legal pausal forms per word
/// (`waqf`), isolated (ibtida + waqf) forms (`iso`), pausal madd classes (`wm`), the ayah-final word joined to the next
/// ayah (`we`), and per-token aux metadata. Read it with `serde_json::from_str` (extra keys such as `license` and
/// `aux_schema` are ignored).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenceAssetV3 {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub profile: serde_json::Value,
    pub inventory: InventoryV3,
    pub ayahs: Vec<AssetAyah>,
}

/// The `|` word-boundary token of `ref-v3`.
pub const WORD_BOUNDARY: char = '|';

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phrase {
    pub name: String,
    pub text: String,
    /// Phonemes in the legacy (v1) labels; `normalize_phonemes_for_reference` converts them.
    pub p: String,
}

/// Non-Quran phrases said around a recitation (isti'adha, takbir, amin...), phonemized with the reference profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhraseAsset {
    pub version: String,
    pub phrases: Vec<Phrase>,
}

impl PhraseAsset {
    /// The bundled `phrases-v1.json` (upstream `src/engine/phrases-v1.json`).
    pub fn bundled() -> PhraseAsset {
        serde_json::from_str(include_str!("../../../../upstream/tilawa-core-2.2.0/src/engine/phrases-v1.json")).expect("bundled phrases-v1.json")
    }
}

fn legacy_to_atomic(c: char) -> Option<char> {
    Some(match c {
        '\u{64e}' => 'a',
        '\u{650}' => 'i',
        '\u{64f}' => 'u',
        '\u{627}' => 'A',
        '\u{6e6}' => 'I',
        '\u{6e5}' => 'U',
        '\u{672}' => '\u{621}',
        '\u{6fe}' => '\u{645}',
        '\u{6ea}' => 'A',
        '\u{640}' => 'A',
        _ => return None,
    })
}

fn short_for_long(c: char) -> Option<char> {
    match c {
        'A' => Some('a'),
        'I' => Some('i'),
        'U' => Some('u'),
        _ => None,
    }
}

/// Convert legacy labels to the reference inventory. Atomic labels already in that inventory are preserved.
pub fn normalize_phonemes_for_reference(phonemes: &[char], index: &ReferenceIndex) -> Vec<char> {
    if index.inventory_id != "tilawa-atomic-v3" || phonemes.iter().all(|p| index.tokens.contains(p)) {
        return phonemes.to_vec();
    }
    let mut out: Vec<char> = Vec::new();
    for &raw in phonemes {
        let p = legacy_to_atomic(raw).unwrap_or(raw);
        if !index.tokens.contains(&p) || Some(p) == index.boundary {
            continue;
        }
        if let Some(short) = short_for_long(p) {
            if out.last() == Some(&short) {
                out.pop();
            }
        }
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    if out.is_empty() { phonemes.to_vec() } else { out }
}

/// `{ surah, ayah }`. Both are `f64` because upstream's `ayah` may be `Infinity` ("the surah's last ayah", in
/// `priorRange`) and compares with `-` against other numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AyahRef {
    pub surah: f64,
    pub ayah: f64,
}

/// Madani (Hafs, 604-page) mushaf page boundaries: `pages[n - 1]` is `[fromSurah, fromAyah, toSurah, toAyah]` of page n.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageAsset {
    pub version: String,
    pub source: String,
    pub source_sha256: String,
    pub pages: Vec<[u32; 4]>,
}

pub fn page_range(asset: &PageAsset, page: i64) -> Result<(AyahRef, AyahRef), String> {
    let p = if page >= 1 { asset.pages.get(page as usize - 1) } else { None };
    let Some(p) = p else { return Err(format!("No Madani page {page}")) };
    Ok((AyahRef { surah: f64::from(p[0]), ayah: f64::from(p[1]) }, AyahRef { surah: f64::from(p[2]), ayah: f64::from(p[3]) }))
}

/// A word of the reference: `WordRef` plus its phoneme range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReferenceWord {
    pub surah: u32,
    pub ayah: u32,
    pub word: u32,
    /// Half-open range in `ReferenceIndex::phonemes`. Empty when fully assimilated into a neighbour.
    pub start: usize,
    pub end: usize,
}

impl ReferenceWord {
    pub fn word_ref(&self) -> WordRef {
        WordRef { surah: self.surah, ayah: self.ayah, word: self.word }
    }
}

/// The members of upstream's `finish(..., extra)` that the loader fills in.
#[derive(Debug, Clone, Default)]
pub struct ReferenceExtra {
    pub word_forms: Vec<Vec<Vec<char>>>,
    pub isolated_word_forms: Vec<Vec<char>>,
    pub word_text: Vec<String>,
    pub boundary: Option<char>,
    pub waqf_forms: Vec<Vec<Vec<char>>>,
    pub wasl_forms: Vec<Option<Vec<char>>>,
    pub aux: AuxStrings,
}

#[derive(Debug)]
pub struct ReferenceIndex {
    pub version: String,
    pub inventory_id: String,
    /// The inventory's tokens, in the order of `compact_tokens` (a CTC id is the position + 1).
    pub tokens: IndexSet<char>,
    /// Every ayah's continuous phonemes, concatenated in mushaf order. Shared (`Arc`) so a `GrowingFit` can own it.
    pub phonemes: Arc<[char]>,
    pub words: Vec<ReferenceWord>,
    /// Supported connected and isolated pronunciations, in word order.
    pub word_forms: Vec<Vec<Vec<char>>>,
    /// Context-free pause pronunciations, kept separate from connected forms.
    pub isolated_word_forms: Vec<Vec<char>>,
    /// Mushaf word text, in word order. Letter identity for parallel phrases.
    pub word_text: Vec<String>,
    pub gram_size: usize,
    /// Every `gram_size`-gram of `phonemes` and the offsets it occurs at, in order of first occurrence.
    pub grams: IndexMap<[char; GRAM_SIZE], Vec<usize>>,
    /// `ref-v3` only. The word-boundary token: in `tokens` (so CTC ids follow the model) but never in `phonemes`;
    /// evidence carries it as a timing signal (see `splitBoundaries`).
    pub boundary: Option<char>,
    /// `ref-v3` only. Legal pausal (waqf) forms of each word, in word order.
    pub waqf_forms: Vec<Vec<Vec<char>>>,
    /// `ref-v3` only. The ayah-final word as joined to the next ayah (wasl); `None` for other words.
    pub wasl_forms: Vec<Option<Vec<char>>>,
    /// `ref-v3` only. Aux metadata aligned 1:1 with `phonemes`.
    pub aux: AuxStrings,
    starts: Vec<usize>,
    /// `parallelPaths`' per-index cache (upstream keeps it in a `WeakMap`).
    pub(crate) parallel_cache: OnceLock<IndexMap<usize, Vec<ParallelPath>>>,
    /// `slotSpans`' per-index cache (upstream keeps it in a `WeakMap`).
    pub(crate) slot_cache: OnceLock<Vec<crate::engine::slot_spans::SlotSpan>>,
}

pub const GRAM_SIZE: usize = 4;

impl ReferenceIndex {
    /// Index into `words` of the word covering a phoneme offset.
    pub fn word_at(&self, offset: usize) -> usize {
        let mut lo: isize = 0;
        let mut hi: isize = self.starts.len() as isize - 1;
        while lo < hi {
            let mid = (lo + hi + 1) >> 1;
            if self.starts[mid as usize] <= offset {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo as usize
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceError(pub String);

impl std::fmt::Display for ReferenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReferenceError {}

/// JS `s.slice(a, b)` on a phoneme string (clamped; empty when `b <= a`).
fn slice(s: &[char], a: usize, b: usize) -> Vec<char> {
    let a = a.min(s.len());
    let b = b.min(s.len());
    if b <= a { Vec::new() } else { s[a..b].to_vec() }
}

fn chars_bmp(s: &str, what: &str) -> Result<Vec<char>, ReferenceError> {
    let v: Vec<char> = s.chars().collect();
    if v.iter().any(|&c| (c as u32) > 0xFFFF) {
        return Err(ReferenceError(format!("{what} holds a character outside the BMP")));
    }
    Ok(v)
}

pub fn load_reference_index(asset: &ReferenceAssetV3) -> Result<ReferenceIndex, ReferenceError> {
    let mut words: Vec<ReferenceWord> = Vec::new();
    let mut word_forms: Vec<Vec<Vec<char>>> = Vec::new();
    let mut isolated_word_forms: Vec<Vec<char>> = Vec::new();
    let mut waqf_forms: Vec<Vec<Vec<char>>> = Vec::new();
    let mut wasl_forms: Vec<Option<Vec<char>>> = Vec::new();
    let mut word_text: Vec<String> = Vec::new();
    let mut aux = AuxStrings::default();
    let mut phonemes: Vec<char> = Vec::new();
    for ayah in &asset.ayahs {
        let p = chars_bmp(&ayah.p, "an ayah's phonemes")?;
        let aux_ayah: [Vec<char>; 5] = [
            ayah.aux.gem.chars().collect(),
            ayah.aux.madd.chars().collect(),
            ayah.aux.tafkheem.chars().collect(),
            ayah.aux.ghunna.chars().collect(),
            ayah.aux.qalqalah.chars().collect(),
        ];
        let empty: Vec<String> = Vec::new();
        for (i, text) in ayah.w.iter().enumerate() {
            let o = *ayah.o.get(i).ok_or_else(|| ReferenceError(format!("ayah {}:{} has no offset for word {}", ayah.s, ayah.a, i + 1)))?;
            // `p` puts `|` between words; the word is everything up to it.
            let end = if i + 1 < ayah.o.len() { ayah.o[i + 1].saturating_sub(1) } else { p.len() };
            let connected = slice(&p, o, end);
            let start = phonemes.len();
            phonemes.extend_from_slice(&connected);
            let add = |dst: &mut String, src: &Vec<char>| dst.extend(slice(src, o, end));
            add(&mut aux.gem, &aux_ayah[0]);
            add(&mut aux.madd, &aux_ayah[1]);
            add(&mut aux.tafkheem, &aux_ayah[2]);
            add(&mut aux.ghunna, &aux_ayah[3]);
            add(&mut aux.qalqalah, &aux_ayah[4]);
            words.push(ReferenceWord { surah: ayah.s, ayah: ayah.a, word: i as u32 + 1, start, end: phonemes.len() });
            let last = i == ayah.w.len() - 1;
            let wasl: Option<Vec<char>> = if last && !ayah.we.is_empty() && ayah.we.chars().ne(connected.iter().copied()) {
                Some(chars_bmp(&ayah.we, "an ayah's final word")?)
            } else {
                None
            };
            let waqf = ayah.waqf.get(i).unwrap_or(&empty);
            let iso = ayah.iso.get(i).unwrap_or(&empty);
            let mut forms: IndexSet<Vec<char>> = IndexSet::new();
            let mut all: Vec<Vec<char>> = vec![connected.clone()];
            for s in waqf.iter().chain(iso.iter()) {
                all.push(chars_bmp(s, "a word form")?);
            }
            if let Some(w) = &wasl {
                all.push(w.clone());
            }
            for f in all {
                if !f.is_empty() {
                    forms.insert(f);
                }
            }
            word_forms.push(forms.into_iter().collect());
            isolated_word_forms.push(match iso.first() {
                Some(s) => chars_bmp(s, "an isolated form")?,
                None => connected.clone(),
            });
            let mut waqf_chars = Vec::new();
            for s in waqf {
                waqf_chars.push(chars_bmp(s, "a waqf form")?);
            }
            waqf_forms.push(waqf_chars);
            wasl_forms.push(wasl);
            word_text.push(text.clone());
        }
    }
    Ok(finish(
        &asset.version,
        &asset.inventory.id,
        &asset.inventory.compact_tokens,
        phonemes,
        words,
        ReferenceExtra { word_forms, isolated_word_forms, word_text, boundary: Some(WORD_BOUNDARY), waqf_forms, wasl_forms, aux },
    ))
}

/// Upstream `finish`: builds the gram table and the word lookup over the loaded pieces.
pub fn finish(version: &str, inventory_id: &str, tokens: &str, phonemes: Vec<char>, words: Vec<ReferenceWord>, extra: ReferenceExtra) -> ReferenceIndex {
    let mut grams: IndexMap<[char; GRAM_SIZE], Vec<usize>> = IndexMap::new();
    if phonemes.len() >= GRAM_SIZE {
        for i in 0..=(phonemes.len() - GRAM_SIZE) {
            let g: [char; GRAM_SIZE] = [phonemes[i], phonemes[i + 1], phonemes[i + 2], phonemes[i + 3]];
            grams.entry(g).or_default().push(i);
        }
    }
    let starts: Vec<usize> = words.iter().map(|w| w.start).collect();
    ReferenceIndex {
        version: version.to_string(),
        inventory_id: inventory_id.to_string(),
        tokens: tokens.chars().collect(),
        phonemes: phonemes.into(),
        words,
        word_forms: extra.word_forms,
        isolated_word_forms: extra.isolated_word_forms,
        word_text: extra.word_text,
        gram_size: GRAM_SIZE,
        grams,
        boundary: extra.boundary,
        waqf_forms: extra.waqf_forms,
        wasl_forms: extra.wasl_forms,
        aux: extra.aux,
        starts,
        parallel_cache: OnceLock::new(),
        slot_cache: OnceLock::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_phrases_load() {
        let p = PhraseAsset::bundled();
        assert_eq!(p.version, "phrases-v1");
        assert!(p.phrases.iter().any(|x| x.name == "istiadha"));
    }

    #[test]
    fn word_at_finds_the_covering_word() {
        let words = vec![
            ReferenceWord { surah: 1, ayah: 1, word: 1, start: 0, end: 3 },
            ReferenceWord { surah: 1, ayah: 1, word: 2, start: 3, end: 5 },
            ReferenceWord { surah: 1, ayah: 1, word: 3, start: 5, end: 9 },
        ];
        let index = finish("t", "t", "abc|", "abcabcabc".chars().collect(), words, ReferenceExtra::default());
        assert_eq!([0, 2, 3, 4, 5, 8, 99].map(|o| index.word_at(o)), [0, 0, 1, 1, 2, 2, 2]);
        assert_eq!(index.grams.get(&['a', 'b', 'c', 'a']).unwrap(), &vec![0, 3]);
    }

    #[test]
    fn page_range_rejects_missing_pages() {
        let a = PageAsset { version: "v".into(), source: "s".into(), source_sha256: "x".into(), pages: vec![[1, 1, 1, 7]] };
        assert!(page_range(&a, 0).is_err());
        assert!(page_range(&a, 2).is_err());
        assert_eq!(page_range(&a, 1).unwrap().1, AyahRef { surah: 1.0, ayah: 7.0 });
    }
}
