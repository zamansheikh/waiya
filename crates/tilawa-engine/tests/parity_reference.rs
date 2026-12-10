//! Parity of `reference`, `parallel-phrases`, `mushaf-marks`, `noisy-channel` and `hypotheses` with upstream's compiled JS.

mod common;

use common::*;
use serde_json::{json, Value};
use tilawa_engine::engine::hypotheses::*;
use tilawa_engine::engine::listener_channel::LISTENER_CHANNEL;
use tilawa_engine::engine::mushaf_marks::{proclitic_onset, waqf_marked};
use tilawa_engine::engine::noisy_channel::*;
use tilawa_engine::engine::parallel_phrases::{letter_skeleton, parallel_paths};
use tilawa_engine::engine::reference::*;

fn hash_strs(xs: impl IntoIterator<Item = String>) -> u32 {
    fnv(&xs.into_iter().collect::<Vec<_>>().join("\u{1}"))
}

fn forms_str(f: &[Vec<char>]) -> String {
    f.iter().map(|x| chars_to_string(x)).collect::<Vec<_>>().join("\u{2}")
}

#[test]
fn reference_index_matches_upstream() {
    let (Some(f), Some(index)) = (fixture("reference.json"), index()) else { return };
    assert_eq!(index.version, f["version"].as_str().unwrap());
    assert_eq!(index.inventory_id, f["inventoryId"].as_str().unwrap());
    assert_eq!(index.tokens.iter().map(|c| c.to_string()).collect::<Vec<_>>(), f["tokens"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect::<Vec<_>>());
    assert_eq!(index.boundary.map(|c| c.to_string()).as_deref(), f["boundary"].as_str());
    assert_eq!(index.gram_size, usize_of(&f["gramSize"]));
    assert_eq!(index.phonemes.len(), usize_of(&f["nPhonemes"]));
    assert_eq!(index.words.len(), usize_of(&f["nWords"]));
    assert_eq!(index.grams.len(), usize_of(&f["nGrams"]));
    assert_eq!(fnv(&chars_to_string(&index.phonemes)), f["phonemesHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.word_text.iter().cloned()), f["wordTextHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.words.iter().map(|w| format!("{}:{}:{}:{}:{}", w.surah, w.ayah, w.word, w.start, w.end))), f["wordsHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.word_forms.iter().map(|x| forms_str(x))), f["formsHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.isolated_word_forms.iter().map(|x| chars_to_string(x))), f["isoHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.waqf_forms.iter().map(|x| forms_str(x))), f["waqfHash"].as_u64().unwrap() as u32);
    assert_eq!(hash_strs(index.wasl_forms.iter().map(|x| x.as_ref().map(|c| chars_to_string(c)).unwrap_or_else(|| "\u{3}".to_string()))), f["waslHash"].as_u64().unwrap() as u32);
    assert_eq!(index.wasl_forms.iter().filter(|x| x.is_some()).count(), usize_of(&f["nWasl"]));
    for (k, s) in [("gem", &index.aux.gem), ("madd", &index.aux.madd), ("tafkheem", &index.aux.tafkheem), ("ghunna", &index.aux.ghunna), ("qalqalah", &index.aux.qalqalah)] {
        assert_eq!((s.chars().count(), fnv(s) as u64), (usize_of(&f["auxHash"][k][0]), f["auxHash"][k][1].as_u64().unwrap()), "aux {k}");
        assert_eq!(s.chars().count(), index.phonemes.len(), "aux {k} is aligned with phonemes");
    }
    // Grams.
    let mut total = 0usize;
    let mut hash: u64 = 0;
    for (g, xs) in &index.grams {
        total += xs.len();
        let key = format!("{}{}:{}:{}", chars_to_string(g), xs.len(), xs[0], xs[xs.len() - 1]);
        hash = (hash * 31 + u64::from(fnv(&key))) & 0xFFFF_FFFF;
    }
    assert_eq!(total, usize_of(&f["gramTotal"]));
    assert_eq!(hash, f["gramHash"].as_u64().unwrap());
    for s in f["gramSamples"].as_array().unwrap() {
        let g = chars(&s[0]);
        let want: Vec<usize> = s[1].as_array().unwrap().iter().map(usize_of).collect();
        assert_eq!(index.grams.get(&[g[0], g[1], g[2], g[3]]), Some(&want));
    }
    // Spot checks.
    for a in f["spot"].as_array().unwrap() {
        let (s, y) = (usize_of(&a["surah"]) as u32, usize_of(&a["ayah"]) as u32);
        let got: Vec<usize> = (0..index.words.len()).filter(|&i| index.words[i].surah == s && index.words[i].ayah == y).collect();
        let want = a["words"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{s}:{y}");
        for (&i, w) in got.iter().zip(want) {
            let rw = index.words[i];
            assert_eq!((i, rw.word as usize, rw.start, rw.end), (usize_of(&w["i"]), usize_of(&w["word"]), usize_of(&w["start"]), usize_of(&w["end"])));
            assert_eq!(chars_to_string(&index.phonemes[rw.start..rw.end]), w["phonemes"].as_str().unwrap());
            assert_eq!(index.word_text[i], w["text"].as_str().unwrap());
            let forms: Vec<String> = index.word_forms[i].iter().map(|x| chars_to_string(x)).collect();
            assert_eq!(json!(forms), w["forms"], "{s}:{y} forms");
            assert_eq!(chars_to_string(&index.isolated_word_forms[i]), w["iso"].as_str().unwrap());
            let waqf: Vec<String> = index.waqf_forms[i].iter().map(|x| chars_to_string(x)).collect();
            assert_eq!(json!(waqf), w["waqf"]);
            assert_eq!(index.wasl_forms[i].as_ref().map(|x| chars_to_string(x)), w["wasl"].as_str().map(str::to_string));
            let aux_of = |a: &str| -> String { a.chars().skip(rw.start).take(rw.end - rw.start).collect() };
            for (k, a) in [("gem", &index.aux.gem), ("madd", &index.aux.madd), ("tafkheem", &index.aux.tafkheem), ("ghunna", &index.aux.ghunna), ("qalqalah", &index.aux.qalqalah)] {
                assert_eq!(aux_of(a), w["aux"][k].as_str().unwrap(), "{s}:{y} aux {k}");
            }
        }
    }
    for p in f["wordAt"].as_array().unwrap() {
        assert_eq!(index.word_at(usize_of(&p[0])), usize_of(&p[1]), "wordAt({})", p[0]);
    }
    for n in f["normalize"].as_array().unwrap() {
        assert_eq!(chars_to_string(&normalize_phonemes_for_reference(&chars(&n["in"]), index)), n["out"].as_str().unwrap(), "normalize {}", n["in"]);
    }
    let phrases = PhraseAsset::bundled();
    let want = f["phrases"].as_array().unwrap();
    assert_eq!(phrases.phrases.len(), want.len());
    for (p, w) in phrases.phrases.iter().zip(want) {
        assert_eq!((p.name.as_str(), p.text.as_str(), p.p.as_str()), (w[0].as_str().unwrap(), w[1].as_str().unwrap(), w[2].as_str().unwrap()));
    }
}

#[test]
fn parallel_paths_match_upstream() {
    let (Some(f), Some(index)) = (fixture("parallel.json"), index()) else { return };
    let map = parallel_paths(index);
    assert_eq!(map.len(), usize_of(&f["keys"]));
    assert_eq!(fnv(&map.keys().map(|k| k.to_string()).collect::<Vec<_>>().join(",")), f["keysHash"].as_u64().unwrap() as u32);
    let mut n = 0usize;
    let mut hash: u64 = 0;
    let mut all = Vec::new();
    for (word, paths) in map {
        for p in paths {
            n += 1;
            let s = format!("{}|{}|{}|{}|{}|{}", word, p.start, p.word, chars_to_string(&p.written), chars_to_string(&p.alt), chars_to_string(&p.alt_word));
            hash = (hash * 31 + u64::from(fnv(&s))) & 0xFFFF_FFFF;
            all.push(p);
        }
    }
    assert_eq!(n, usize_of(&f["paths"]));
    assert_eq!(hash, f["hash"].as_u64().unwrap());
    let check = |p: &tilawa_engine::engine::parallel_phrases::ParallelPath, w: &Value| {
        assert_eq!((p.start, p.word), (usize_of(&w["start"]), usize_of(&w["word"])));
        assert_eq!(chars_to_string(&p.written), w["written"].as_str().unwrap());
        assert_eq!(chars_to_string(&p.alt), w["alt"].as_str().unwrap());
        assert_eq!(chars_to_string(&p.alt_word), w["altWord"].as_str().unwrap());
    };
    for (p, w) in all.iter().zip(f["first"].as_array().unwrap()) {
        check(p, w);
    }
    let last = f["last"].as_array().unwrap();
    for (p, w) in all[all.len() - last.len()..].iter().zip(last) {
        check(p, w);
    }
    // The same index answers from the cache.
    assert!(std::ptr::eq(map, parallel_paths(index)));
    for s in f["skel"].as_array().unwrap() {
        assert_eq!(letter_skeleton(s[0].as_str().unwrap()), s[1].as_str().unwrap(), "letterSkeleton({})", s[0]);
    }
    let mut h: u64 = 0;
    for t in &index.word_text {
        h = (h * 31 + u64::from(fnv(&letter_skeleton(t)))) & 0xFFFF_FFFF;
    }
    assert_eq!(h, f["skelHash"].as_u64().unwrap());
}

#[test]
fn mushaf_marks_match_upstream() {
    let Some(f) = fixture("marks.json") else { return };
    let (lo, hi) = (i64_of(&f["range"][0]), i64_of(&f["range"][1]));
    let (mut w, mut p): (u64, u64) = (0, 0);
    for i in lo..hi {
        if waqf_marked(i) {
            w = (w * 31 + i as u64) & 0xFFFF_FFFF;
        }
        if proclitic_onset(i) {
            p = (p * 31 + i as u64) & 0xFFFF_FFFF;
        }
    }
    assert_eq!((w, p), (f["waqfHash"].as_u64().unwrap(), f["procliticHash"].as_u64().unwrap()));
}

#[test]
fn noisy_channel_matches_upstream() {
    let Some(f) = fixture("noisy.json") else { return };
    let ch = channel_from_counts(&LISTENER_CHANNEL);
    for (w, row) in ch.log_sub.iter().enumerate() {
        for (h, v) in row.iter().enumerate() {
            assert_close(*v, num(&f["channel"]["logSub"][w][h]), 1e-12, &format!("logSub[{w}][{h}]"));
        }
    }
    for (i, v) in ch.log_del.iter().enumerate() {
        assert_close(*v, num(&f["channel"]["logDel"][i]), 1e-12, "logDel");
    }
    for (i, v) in ch.log_ins.iter().enumerate() {
        assert_close(*v, num(&f["channel"]["logIns"][i]), 1e-12, "logIns");
    }
    assert_eq!(ch.cut, num(&f["channel"]["cut"]));
    for (i, s) in f["spans"].as_array().unwrap().iter().enumerate() {
        let heard: Vec<char> = s["heard"].as_array().unwrap().iter().map(|c| chars(c)[0]).collect();
        let written: Vec<char> = s["written"].as_array().unwrap().iter().map(|c| chars(c)[0]).collect();
        assert_close(span_log_p(&heard, &written, &ch), num(&s["logP"]), 1e-12, &format!("spanLogP {i}"));
    }
    let want_empty: ChannelCounts = serde_json::from_value(f["emptyCounts"].clone()).unwrap();
    assert_eq!(empty_counts(&['ب', 'ت'], Some(2.0)), want_empty);
    let phones = LISTENER_CHANNEL.phones.clone();
    let mut counts = empty_counts(&phones, Some(1.5));
    for p in f["accum"].as_array().unwrap() {
        accumulate_channel(&mut counts, &chars(&p[0]), &chars(&p[1]));
    }
    let want: ChannelCounts = serde_json::from_value(f["counts"].clone()).unwrap();
    assert_eq!(counts, want);
    assert!(counts.n_written > 1000.0);
}

#[test]
fn hypotheses_match_upstream() {
    let Some(f) = fixture("hypotheses.json") else { return };
    let mut resolved = 0;
    for (si, s) in f.as_array().unwrap().iter().enumerate() {
        let o = &s["opts"];
        let mut h = Hypotheses::new(HypothesisOptions {
            k: o.get("k").map(usize_of),
            resolve_after: o.get("resolveAfter").map(usize_of),
            min_lead_share: o.get("minLeadShare").map(num),
            drop_after: o.get("dropAfter").map(usize_of),
        });
        for (ti, step) in s["steps"].as_array().unwrap().iter().enumerate() {
            let at = format!("script {si} step {ti}");
            if step.get("reset").is_some() {
                h.reset();
                assert_eq!(h.retained().len(), usize_of(&step["retained"]), "{at}");
                continue;
            }
            let pool: Vec<HypothesisCandidate> = step["pool"].as_array().unwrap().iter().map(|c| HypothesisCandidate { first_word: usize_of(&c["firstWord"]), last_word: usize_of(&c["lastWord"]), score: num(&c["score"]) }).collect();
            let r = h.update(&pool, num(&step["required"]));
            assert_eq!(r.resolved, step["resolved"].as_bool().unwrap(), "{at}");
            resolved += r.resolved as usize;
            let want = step["retained"].as_array().unwrap();
            assert_eq!(h.retained().len(), want.len(), "{at}");
            for (g, w) in h.retained().iter().zip(want) {
                assert_eq!((g.first_word, g.last_word, g.led, g.missed, g.extended), (usize_of(&w["firstWord"]), usize_of(&w["lastWord"]), usize_of(&w["led"]), usize_of(&w["missed"]), w["extended"].as_bool().unwrap()), "{at}");
                assert_eq!(g.score, num(&w["score"]), "{at}");
                let leads: Vec<f64> = w["leads"].as_array().unwrap().iter().map(num).collect();
                assert_eq!(g.leads, leads, "{at}");
            }
        }
    }
    assert!(resolved > 0, "the scripts reach a resolution");
}
