//! Parity of `multihead` and `gap-decode` with upstream's compiled JS, and serde of the evidence and events against the
//! recorded upstream runs.

mod common;

use common::*;
use serde_json::{json, Value};
use tilawa_engine::engine::events::*;
use tilawa_engine::engine::evidence::*;
use tilawa_engine::engine::gap_decode::*;
use tilawa_engine::engine::multihead::*;

fn phoneme(v: &Value) -> GapPhoneme {
    serde_json::from_value(v.clone()).unwrap()
}

fn phonemes(v: &Value) -> Vec<GapPhoneme> {
    v.as_array().unwrap().iter().map(phoneme).collect()
}

#[test]
fn gap_decode_matches_upstream() {
    let Some(f) = fixture("gap.json") else { return };
    assert_eq!((GAP_PAD_S, GAP_MIN_CONF), (num(&f["consts"][0]), num(&f["consts"][1])));
    for m in f["minFrames"].as_array().unwrap() {
        assert_eq!(min_gap_frames(num(&m[0])), i64_of(&m[1]), "minGapFrames({})", m[0]);
    }
    for (i, p) in f["places"].as_array().unwrap().iter().enumerate() {
        let g = &p["gap"];
        let gap = WordGap { from_frame: i64_of(&g["fromFrame"]), to_frame: i64_of(&g["toFrame"]), left: "x".into(), right: "y".into() };
        let out = place_gap(&phonemes(&p["phonemes"]), &gap, &phonemes(&p["kept"]));
        json_close(&serde_json::to_value(&out).unwrap(), &p["out"], 0.0, &format!("placeGap {i}"));
    }
    for (i, c) in f["carries"].as_array().unwrap().iter().enumerate() {
        let ph: Vec<GapPhoneme> = c["phones"].as_array().unwrap().iter().map(|x| GapPhoneme { p: x["p"].as_str().unwrap().into(), start: 0, end: 0, conf: 0.0, seam_insertions: None }).collect();
        assert_eq!(gap_carries_addition(&ph), c["v"].as_bool().unwrap(), "gapCarriesAddition {i}");
    }
    for (i, r) in f["recov"].as_array().unwrap().iter().enumerate() {
        let out = recover_gap_phonemes(&phonemes(&r["decoded"]), i64_of(&r["gapStart"]), i64_of(&r["gapEnd"]), r["left"].as_str().unwrap(), r["right"].as_str().unwrap());
        json_close(&serde_json::to_value(&out).unwrap(), &r["out"], 0.0, &format!("recoverGapPhonemes {i}"));
    }
    let Some(index) = index() else { return };
    let mut any = 0;
    let mut recorded = 0;
    for (i, c) in f["inter"].as_array().unwrap().iter().enumerate() {
        let obs: Vec<GapPhoneme> = match c["golden"].as_str() {
            Some(name) => {
                let Some(g) = golden(name) else { continue };
                recorded += 1;
                let mut all: Vec<GapPhoneme> = evidence_of(&g).iter().flat_map(|e| e.phonemes.clone()).filter(|p| p.p != "|").collect();
                if let Some(r) = c.get("obsRange") {
                    all = all[usize_of(&r[0])..usize_of(&r[1])].to_vec();
                }
                all
            }
            None => {
                // The fixture's synthetic case has no golden; the same empty-window call returns nothing either way.
                vec![GapPhoneme { p: "ب".into(), start: 0, end: 0, conf: 0.9, seam_insertions: None }; 3]
            }
        };
        let word_at = |o: usize| index.word_at(o);
        let word_text = |wi: usize| chars_to_string(&index.phonemes[index.words[wi].start..index.words[wi].end]);
        let out = inter_word_gaps(&InterWordGapsArgs {
            phonemes: &index.phonemes,
            from: usize_of(&c["from"]),
            to: usize_of(&c["to"]),
            word_at: &word_at,
            word_text: &word_text,
            obs: &obs,
            min_frames: i64_of(&c["minFrames"]),
            min_conf: c["minConf"].as_f64(),
        });
        let got: Vec<Value> = out.iter().map(|g| json!({"fromFrame": g.from_frame, "toFrame": g.to_frame, "left": g.left, "right": g.right})).collect();
        json_close(&json!(got), &c["out"], 0.0, &format!("interWordGaps {i}"));
        any += out.len();
    }
    // Only the recorded runs have real gaps; without them (CI, a fresh clone) the check above still ran on the rest.
    if recorded == 0 {
        eprintln!("skipped: no recorded runs, so no real gaps to find");
        return;
    }
    assert!(any > 0, "some real gaps are found");
}

fn sum(xs: &[f64]) -> f64 {
    let mut s = 0.0;
    for x in xs {
        s += x;
    }
    s
}

fn check_summary(h: &MultiHeadPosteriors, want: &Value, at: &str) {
    assert_eq!((h.start_frame, h.n_frames, h.vocab), (i64_of(&want["startFrame"]), i64_of(&want["nFrames"]), usize_of(&want["vocab"])), "{at}");
    let arr = |v: &Option<Vec<f64>>, w: &Value, what: &str| match (v, w) {
        (None, Value::Null) => {}
        (Some(v), w) if !w.is_null() => {
            assert_eq!(v.len(), usize_of(&w[0]), "{at} {what} length");
            assert_close(sum(v), num(&w[1]), 1e-12, &format!("{at} {what} sum"));
        }
        (v, w) => panic!("{at} {what}: {} vs {w}", v.is_some()),
    };
    arr(&h.inter1, &want["inter1"], "inter1");
    arr(&h.snr, &want["snr"], "snr");
    match (&h.aux, &want["aux"]) {
        (None, Value::Null) => {}
        (Some(a), w) if !w.is_null() => {
            assert_eq!((a.start_frame, a.n_frames), (i64_of(&w["startFrame"]), i64_of(&w["nFrames"])), "{at} aux");
            let lens = &w["lens"];
            for (k, v) in [("timing", &a.timing), ("gem", &a.gem), ("boundary", &a.boundary), ("conf", &a.conf), ("speechState", &a.speech_state), ("tafkheem", &a.tafkheem), ("ghunna", &a.ghunna), ("qalqalah", &a.qalqalah)] {
                arr(v, lens.get(k).unwrap_or(&Value::Null), k);
            }
        }
        (a, w) => panic!("{at} aux: {} vs {w}", a.is_some()),
    }
}

fn opt(v: &Value) -> Option<f64> {
    if v.is_null() { None } else { Some(num(v)) }
}

fn opt3(v: Option<[f32; 3]>) -> Value {
    match v {
        None => Value::Null,
        Some(a) => json!([f64::from(a[0]), f64::from(a[1]), f64::from(a[2])]),
    }
}

#[test]
fn multihead_matches_upstream() {
    let Some(f) = fixture("multihead.json") else { return };
    for g in f.as_array().unwrap() {
        let name = g["golden"].as_str().unwrap();
        let Some(gold) = golden(name) else { continue };
        let evidence = evidence_of(&gold);
        let chunks: Vec<&MultiHeadPosteriors> = evidence.iter().filter_map(|e| e.heads.as_ref()).collect();
        // HeadsBuffer, replayed.
        let mut buf = HeadsBuffer::new();
        for (si, s) in g["script"].as_array().unwrap().iter().enumerate() {
            let at = format!("{name} script {si}");
            match s["op"].as_str().unwrap() {
                "add" => buf.add(chunks[usize_of(&s["chunk"])]),
                _ => {
                    let t = buf.take(i64_of(&s["n"]));
                    match (&t, &s["result"]) {
                        (None, Value::Null) => {}
                        (Some(t), w) if !w.is_null() => check_summary(t, w, &at),
                        (t, w) => panic!("{at}: {} vs {w}", t.is_some()),
                    }
                }
            }
            assert_eq!((buf.length(), buf.start_frame), (i64_of(&s["length"]), i64_of(&s["startFrame"])), "{at}");
        }
        // One take, value by value.
        let mut b2 = HeadsBuffer::new();
        b2.add(chunks[0]);
        b2.add(chunks[1]);
        let full = b2.take(5).unwrap();
        let w = &g["fullTake"];
        assert_eq!((full.start_frame, full.n_frames), (i64_of(&w["startFrame"]), i64_of(&w["nFrames"])));
        let same = |a: &Vec<f64>, b: &Value| assert_eq!(*a, b.as_array().unwrap().iter().map(num).collect::<Vec<f64>>());
        same(full.inter1.as_ref().unwrap(), &w["inter1"]);
        same(full.snr.as_ref().unwrap(), &w["snr"]);
        let a = full.aux.as_ref().unwrap();
        assert_eq!((a.start_frame, a.n_frames), (i64_of(&w["aux"]["startFrame"]), i64_of(&w["aux"]["nFrames"])));
        same(a.timing.as_ref().unwrap(), &w["aux"]["timing"]);
        same(a.speech_state.as_ref().unwrap(), &w["aux"]["speechState"]);
        same(a.qalqalah.as_ref().unwrap(), &w["aux"]["qalqalah"]);
        assert_eq!(serde_json::to_value(a).unwrap().as_object().unwrap().len(), w["aux"].as_object().unwrap().len());

        // HeadFrames.
        let q = &g["heads"];
        let mut hf = HeadFrames::new(Some(1));
        for c in &chunks {
            hf.append(c).unwrap();
        }
        let flags: Vec<bool> = q["flags"].as_array().unwrap().iter().map(|b| b.as_bool().unwrap()).collect();
        assert_eq!(vec![hf.has_inter1(), hf.has_conf(), hf.has_snr(), hf.has_timing(), hf.has_speech_state(), hf.has_articulatory(), hf.has_any()], flags);
        assert_eq!((hf.end, hf.aux_end), (i64_of(&q["end"]), i64_of(&q["auxEnd"])));
        for r in q["rowSamples"].as_array().unwrap() {
            let row = hf.inter1_row(i64_of(&r["frame"])).unwrap();
            let want: Vec<f64> = r["row"].as_array().unwrap().iter().map(num).collect();
            assert_eq!(row.len(), want.len());
            for (a, b) in row.iter().zip(&want) {
                assert_close(*a, *b, 1e-12, "inter1 row");
            }
            assert_close(row_entropy(row), num(&r["entropy"]), 1e-12, "rowEntropy");
        }
        for c in q["nll"].as_array().unwrap() {
            let labels: Vec<usize> = c["labels"].as_array().unwrap().iter().map(usize_of).collect();
            match (hf.inter1_nll(&labels, i64_of(&c["from"]), i64_of(&c["to"])), &c["v"]) {
                (None, Value::Null) => {}
                (Some(v), w) if !w.is_null() => assert_close(v, num(w), 1e-12, "inter1Nll"),
                (v, w) => panic!("inter1Nll: {v:?} vs {w}"),
            }
        }
        for c in q["stats"].as_array().unwrap() {
            let s = hf.stats(i64_of(&c["from"]), i64_of(&c["to"]));
            let v = &c["v"];
            for (k, got) in [("entropy", s.entropy), ("confMean", s.conf_mean), ("confMin", s.conf_min), ("snr", s.snr), ("silenceMean", s.silence_mean), ("speechMean", s.speech_mean), ("nonSpeechMean", s.non_speech_mean)] {
                match (got, v.get(k)) {
                    (None, None) => {}
                    (Some(a), Some(b)) => assert_close(a, num(b), 1e-12, &format!("stats.{k}")),
                    (a, b) => panic!("stats.{k}: {a:?} vs {b:?}"),
                }
            }
        }
        for c in q["silence"].as_array().unwrap() {
            let got = hf.max_silence_span_ms(i64_of(&c["from"]), i64_of(&c["to"]), opt(&c["th"]));
            assert_eq!(got, opt(&c["v"]), "maxSilenceSpanMs {c}");
        }
        for p in q["point"].as_array().unwrap() {
            let f = i64_of(&p["aux"]);
            match (hf.timing_row(f), &p["timing"]) {
                (None, Value::Null) => {}
                (Some(t), w) if !w.is_null() => {
                    assert_eq!(t.len(), usize_of(&w[0]));
                    assert_close(sum(t), num(&w[1]), 1e-12, "timing");
                }
                (t, w) => panic!("timingRow: {} vs {w}", t.is_some()),
            }
            assert_eq!(hf.gem_at(f), opt(&p["gem"]));
            assert_eq!(hf.boundary_at(f), opt(&p["boundary"]));
            assert_eq!(opt3(hf.speech_state_at(f)), p["speech"]);
            assert_eq!(opt3(hf.tafkheem_at(f)), p["taf"]);
            assert_eq!(opt3(hf.ghunna_at(f)), p["ghunna"]);
            assert_eq!(opt3(hf.qalqalah_at(f)), p["qal"]);
        }
        let d = &q["afterDrop"];
        let at = i64_of(&d["at"]);
        hf.drop_before(at);
        assert_eq!((hf.inter1_row(at - 1).is_none(), hf.inter1_row(at).is_some()), (d["row0"].as_bool().unwrap(), d["row1"].as_bool().unwrap()));
        let s = hf.stats(at - 3, at + 3);
        for (k, got) in [("confMean", s.conf_mean), ("snr", s.snr), ("speechMean", s.speech_mean)] {
            match (got, d["stats"].get(k)) {
                (None, None) => {}
                (Some(a), Some(b)) => assert_close(a, num(b), 1e-12, k),
                (a, b) => panic!("after drop {k}: {a:?} vs {b:?}"),
            }
        }
        assert_eq!(vec![hf.has_inter1(), hf.has_speech_state()], vec![d["flags"][0].as_bool().unwrap(), d["flags"][1].as_bool().unwrap()]);
        assert_eq!([hf.gem_at(2 * at - 1), hf.gem_at(2 * at)], [opt(&d["aux"][0]), opt(&d["aux"][1])]);

        // splitBoundaries.
        for (c, s) in evidence.iter().take(60).zip(g["split"].as_array().unwrap()) {
            let (e, b) = split_boundaries(c, Some('|'));
            assert_eq!((c.phonemes.len(), e.phonemes.len()), (usize_of(&s[0]), usize_of(&s[1])));
            assert_eq!(json!(b), s[2]);
            assert_eq!(matches!(e, std::borrow::Cow::Borrowed(_)), s[3].as_bool().unwrap());
        }
        for (c, s) in evidence.iter().take(5).zip(g["noB"].as_array().unwrap()) {
            let (e, b) = split_boundaries(c, None);
            assert_eq!((matches!(e, std::borrow::Cow::Borrowed(_)), b.len()), (s[0].as_bool().unwrap(), usize_of(&s[1])));
        }
        for m in g["merges"].as_array().unwrap() {
            let row: Vec<f64> = m["row"].as_array().unwrap().iter().map(num).collect();
            let out = merge_boundary_into_blank(&row, usize_of(&m["id"]));
            let want: Vec<f64> = m["out"].as_array().unwrap().iter().map(num).collect();
            assert_eq!(out.len(), want.len());
            for (a, b) in out.iter().zip(&want) {
                assert_close(*a, *b, 1e-12, "mergeBoundaryIntoBlank");
            }
        }
    }
}

#[test]
fn every_golden_evidence_chunk_round_trips() {
    let mut chunks = 0;
    for name in ["fatiha-alafasy.free", "fatiha-alafasy.mem", "fatiha-skip4-alafasy.free", "fatiha-skip4-alafasy.mem", "ikhlas-husary.free", "ikhlas-husary.mem", "kursi-alafasy.free", "kursi-alafasy.mem", "mulk1-5-skip3-husary.free", "mulk1-5-skip3-husary.mem"] {
        let Some(g) = golden(name) else { continue };
        for (i, c) in g["evidence"].as_array().unwrap().iter().enumerate() {
            let e: PhonemeEvidence = serde_json::from_value(c.clone()).unwrap_or_else(|e| panic!("{name} chunk {i}: {e}"));
            json_close(&serde_json::to_value(&e).unwrap(), c, 0.0, &format!("{name} chunk {i}"));
            chunks += 1;
        }
    }
    eprintln!("{chunks} evidence chunks");
}

#[test]
fn golden_events_round_trip() {
    let mut counts = (0, 0, 0);
    for name in ["fatiha-alafasy.free", "fatiha-alafasy.mem", "fatiha-skip4-alafasy.free", "fatiha-skip4-alafasy.mem", "ikhlas-husary.free", "ikhlas-husary.mem", "kursi-alafasy.free", "kursi-alafasy.mem", "mulk1-5-skip3-husary.free", "mulk1-5-skip3-husary.mem"] {
        let Some(g) = golden(name) else { continue };
        for key in ["subscribed", "returned"] {
            for (i, ev) in g[key].as_array().unwrap().iter().enumerate() {
                let at = format!("{name} {key}[{i}]");
                let mut want = ev.clone();
                if want["type"] == "capabilities" {
                    // `src/session.ts` adds these to the research event; they belong to the session port.
                    for k in ["tier", "backend", "modelRelease", "modelSha256"] {
                        want.as_object_mut().unwrap().remove(k);
                    }
                }
                let parsed: EngineEvent = serde_json::from_value(want.clone()).unwrap_or_else(|e| panic!("{at}: {e}"));
                match &parsed {
                    EngineEvent::Position(p) => {
                        counts.0 += 1;
                        assert_eq!(p.v, EVENT_SCHEMA_VERSION);
                    }
                    EngineEvent::Checker(_) => counts.1 += 1,
                    EngineEvent::Capabilities(_) => counts.2 += 1,
                }
                json_close(&serde_json::to_value(&parsed).unwrap(), &want, 0.0, &at);
            }
        }
    }
    eprintln!("(position, checker, capabilities) = {counts:?}");
}

#[test]
fn optional_event_fields_follow_the_serde_rules() {
    // `null` fields are written; absent optional fields are not.
    let e = PositionEvent {
        v: 1,
        time_ms: 840.0,
        reference_version: "ref-v3".into(),
        expected: None,
        observed: vec![],
        state: TrackerState::Acquiring,
        hold: None,
        relocated: None,
        span_hold: None,
        withdrawn: None,
        trace: None,
        hypotheses: None,
    };
    let v = serde_json::to_value(EngineEvent::Position(e)).unwrap();
    assert_eq!(v, json!({"type": "position", "v": 1, "timeMs": 840.0, "referenceVersion": "ref-v3", "expected": null, "observed": [], "state": "acquiring"}));
    let t: TrackerTrace = serde_json::from_value(json!({"shortlist": [], "transition": {"from": null, "to": "locked"}, "path": null, "decision": null})).unwrap();
    assert_eq!(t.transition.from, None);
    let hold: PositionEvent = serde_json::from_value(json!({"v": 1, "timeMs": 1, "referenceVersion": "r", "expected": {"surah": 1, "ayah": 1, "word": 1}, "observed": [], "state": "locked", "hold": "start", "spanHold": true, "relocated": {"from": {"surah": 1, "ayah": 1, "word": 1}, "to": {"surah": 1, "ayah": 1, "word": 2}}})).unwrap();
    assert_eq!((hold.hold, hold.span_hold), (Some(Hold::Start), Some(true)));
    assert!(hold.relocated.is_some());
}
