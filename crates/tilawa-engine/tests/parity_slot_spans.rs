//! `slot_spans` against upstream's compiled code (`tests/fixtures/slot-spans.json`, from slot-spans-gen.mjs).

mod common;

use serde_json::Value;
use tilawa_engine::engine::slot_spans::{
    continuation_decision, longest_span_at, slot_spans, span_id, word_substring_cost, ContinuationCandidate,
};

fn chars(v: &Value) -> Vec<char> {
    v.as_str().unwrap().chars().collect()
}

#[test]
fn slot_spans_word_fits_and_continuations_match_upstream() {
    let Some(index) = common::index() else { return };
    let f: Value = serde_json::from_str(include_str!("fixtures/slot-spans.json")).unwrap();

    let spans = slot_spans(index);
    let want = f["spans"].as_array().unwrap();
    assert_eq!(spans.len(), want.len(), "span count");
    for (got, want) in spans.iter().zip(want) {
        let ints = |k: &str| -> Vec<usize> { want[k].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect() };
        assert_eq!(got.starts, ints("starts"));
        assert_eq!(got.length, want["length"].as_u64().unwrap() as usize);
        assert_eq!(got.slots, ints("slots"));
    }

    for c in f["wsc"].as_array().unwrap() {
        let got = word_substring_cost(&chars(&c["word"]), &chars(&c["heard"]), c["tail"].as_bool().unwrap());
        match (&got, &c["out"]) {
            (None, Value::Null) => {}
            (Some(g), w) if !w.is_null() => {
                assert_eq!(g.edits, w["edits"].as_f64().unwrap(), "edits {c}");
                assert_eq!(g.phones as u64, w["phones"].as_u64().unwrap());
                assert_eq!(g.end as u64, w["end"].as_u64().unwrap());
            }
            _ => panic!("wordSubstringCost differs on {c}: {got:?}"),
        }
    }

    let margin = |n: f64| 1.0 + n / 30.0;
    for c in f["cd"].as_array().unwrap() {
        let cands: Vec<ContinuationCandidate> = c["cands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| ContinuationCandidate { id: x["id"].as_i64().unwrap(), phonemes: chars(&x["phonemes"]) })
            .collect();
        let got = continuation_decision(&chars(&c["heard"]), &cands, c["current"].as_i64().unwrap(), &margin, 0.35);
        match (&got, &c["out"]) {
            (None, Value::Null) => {}
            (Some(g), w) if !w.is_null() => {
                assert_eq!(g.id, w["id"].as_i64().unwrap());
                assert_eq!(g.edits, w["edits"].as_f64().unwrap());
                assert_eq!(g.phones as u64, w["phones"].as_u64().unwrap());
            }
            _ => panic!("continuationDecision differs on {c}: {got:?}"),
        }
    }

    for c in f["lsa"].as_array().unwrap() {
        let got = longest_span_at(spans, c["word"].as_u64().unwrap() as usize).map(span_id);
        assert_eq!(got.as_deref(), c["out"].as_str(), "longestSpanAt {c}");
    }
}
