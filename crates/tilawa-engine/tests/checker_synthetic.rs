//! The checker on synthetic recitations with mistakes (wrong, omitted and added words, skipped ayahs, self-correction,
//! uncertain decisions; both confirm policies; free and memorization mode; several surahs), against upstream's compiled
//! engine. `tests/fixtures/checker.json` is made by `tests/fixtures/checker-gen.mjs`: per scenario the evidence cells and,
//! for each cell, the position events upstream's tracker returned and the checker events upstream's checker returned. The
//! Rust checker is fed upstream's tracker output, so this tests the checker alone.

mod common;

use serde_json::Value;
use tilawa_engine::engine::checker::{create_checker, CheckerMode, CheckerOptions, CheckerPolicy, Confirm, DeclaredPassage};
use tilawa_engine::engine::events::EngineEvent;
use tilawa_engine::engine::evidence::PhonemeEvidence;
use tilawa_engine::engine::reference::PhraseAsset;

fn events(v: &Value) -> Vec<EngineEvent> {
    v.as_array().unwrap().iter().map(|e| serde_json::from_value(e.clone()).unwrap_or_else(|err| panic!("{err}: {e}"))).collect()
}

fn compare(mine: &[EngineEvent], want: &Value, what: &str) {
    let got = serde_json::to_value(mine).unwrap();
    common::json_close(&got, want, 1e-9, what);
}

#[test]
fn checker_matches_upstream_on_synthetic_mistakes() {
    let Some(fixture) = common::fixture("checker.json") else { return };
    let Some(index) = common::index_arc() else { return };
    let mut states = std::collections::BTreeMap::<String, usize>::new();
    for sc in fixture.as_array().unwrap() {
        let name = sc["name"].as_str().unwrap();
        let declared = &sc["declared"];
        let passage = if declared.is_null() {
            None
        } else {
            Some(DeclaredPassage { from: serde_json::from_value(declared["from"].clone()).unwrap(), to: serde_json::from_value(declared["to"].clone()).unwrap() })
        };
        let confirm = match sc["policy"]["confirm"]["after"].as_str() {
            Some("next-word") => Some(Confirm::NextWord),
            Some("delay") => Some(Confirm::Delay { ms: sc["policy"]["confirm"]["ms"].as_f64().unwrap() }),
            _ => None,
        };
        let options = CheckerOptions {
            phrases: Some(PhraseAsset::bundled()),
            policy: Some(CheckerPolicy { count_resolved: Some(false), confirm, ..Default::default() }),
            passage,
            mode: if sc["mode"].as_str() == Some("pronunciation") { Some(CheckerMode::Pronunciation) } else { None },
            ..Default::default()
        };
        let mut checker = create_checker(index.clone(), options);
        let cells = sc["steps"].as_array().unwrap();
        let evidence: Vec<PhonemeEvidence> = sc["evidence"].as_array().unwrap().iter().map(|c| serde_json::from_value(c.clone()).unwrap()).collect();
        assert_eq!(cells.len(), evidence.len(), "{name}: one step per cell");
        for (i, (e, step)) in evidence.iter().zip(cells).enumerate() {
            let got = checker.push(e, &events(&step["tracker"]));
            for g in &got {
                if let EngineEvent::Checker(c) = g {
                    *states.entry(format!("{:?}:{:?}", c.error_class, c.state)).or_default() += 1;
                }
            }
            compare(&got, &step["checker"], &format!("{name} cell {i}"));
        }
        let end = &sc["end"];
        compare(&checker.end(&events(&end["tracker"])), &end["checker"], &format!("{name} end"));
        let mistakes: Vec<EngineEvent> = checker.mistakes().into_iter().map(EngineEvent::Checker).collect();
        compare(&mistakes, &sc["mistakes"], &format!("{name} mistakes"));
    }
    eprintln!("checker events by class and state: {states:?}");
}
