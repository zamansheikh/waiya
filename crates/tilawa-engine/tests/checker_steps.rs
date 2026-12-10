//! The checker against upstream's own tracker output: for every recorded run (`parity/golden/<clip>.<free|mem>.json` and
//! its `.steps.json`, made by `parity/steps.mjs`), feed the checker each evidence cell with the position events upstream's
//! tracker returned for it, as `runtime/session.ts` does, and compare the `checker` events, the end events and
//! `mistakes()` with what upstream's checker said. This tests the checker alone.
//!
//! Skips (with a message) when the goldens or the reference asset are absent (`TILAWA_GOLDEN_DIR`, `TILAWA_REF_V3`).

mod common;

use serde_json::Value;
use tilawa_engine::engine::checker::{create_checker, CheckerOptions, CheckerPolicy, DeclaredPassage};
use tilawa_engine::engine::events::EngineEvent;
use tilawa_engine::engine::reference::PhraseAsset;

const CLIPS: [&str; 5] = ["fatiha-alafasy", "fatiha-skip4-alafasy", "ikhlas-husary", "kursi-alafasy", "mulk1-5-skip3-husary"];

fn steps_file(name: &str) -> Option<Value> {
    let path = common::golden_dir().join(format!("{name}.steps.json"));
    match std::fs::read_to_string(&path) {
        Ok(s) => Some(serde_json::from_str(&s).unwrap()),
        Err(_) => {
            eprintln!("skipped: {} is absent", path.display());
            None
        }
    }
}

fn events(v: &Value) -> Vec<EngineEvent> {
    v.as_array().unwrap().iter().map(|e| serde_json::from_value(e.clone()).unwrap_or_else(|err| panic!("{err}: {e}"))).collect()
}

/// Mine (serialized) against upstream's: every key and value, numbers within 1e-9.
fn compare(mine: &[EngineEvent], want: &Value, what: &str) {
    let got = serde_json::to_value(mine).unwrap();
    common::json_close(&got, want, 1e-9, what);
}

pub fn run(name: &str) -> Option<(usize, f64, f64)> {
    let index = common::index_arc()?;
    let golden = common::golden(name)?;
    let steps = steps_file(name)?;
    let evidence = common::evidence_of(&golden);
    let declared = &steps["declared"];
    let passage = if declared.is_null() {
        None
    } else {
        Some(DeclaredPassage { from: serde_json::from_value(declared["from"].clone()).unwrap(), to: serde_json::from_value(declared["to"].clone()).unwrap() })
    };
    let options = CheckerOptions {
        phrases: Some(PhraseAsset::bundled()),
        policy: Some(CheckerPolicy { count_resolved: Some(false), ..Default::default() }),
        passage,
        ..Default::default()
    };
    let mut checker = create_checker(index, options);
    let cells = steps["steps"].as_array().unwrap();
    assert_eq!(cells.len(), evidence.len(), "{name}: one step per evidence cell");
    let (mut total, mut worst) = (0.0f64, 0.0f64);
    for (i, (e, step)) in evidence.iter().zip(cells).enumerate() {
        let tracker = events(&step["tracker"]);
        let t0 = std::time::Instant::now();
        let got = checker.push(e, &tracker);
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        total += dt;
        worst = worst.max(dt);
        compare(&got, &step["checker"], &format!("{name} cell {i}"));
    }
    let end = &steps["end"];
    let got = checker.end(&events(&end["tracker"]));
    compare(&got, &end["checker"], &format!("{name} end"));
    let mistakes: Vec<EngineEvent> = checker.mistakes().into_iter().map(EngineEvent::Checker).collect();
    compare(&mistakes, &steps["mistakes"], &format!("{name} mistakes"));
    Some((evidence.len(), total / evidence.len() as f64, worst))
}

#[test]
fn checker_matches_upstream_on_recorded_runs() {
    let mut ran = 0;
    for clip in CLIPS {
        for mode in ["free", "mem"] {
            let name = format!("{clip}.{mode}");
            if let Some((n, avg, worst)) = run(&name) {
                eprintln!("{name}: {n} cells, push avg {avg:.3} ms, worst {worst:.3} ms");
                ran += 1;
            }
        }
    }
    if ran == 0 {
        eprintln!("skipped: no goldens");
    }
}
