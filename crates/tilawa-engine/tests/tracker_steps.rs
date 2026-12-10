//! The tracker against upstream's compiled tracker, one evidence cell at a time.
//!
//! - `golden_steps_match_upstream`: the recorded real runs (`parity/golden/<clip>.<free|mem>.steps.json`, made by
//!   `parity/steps.mjs`): each cell through `tracker_input` + `push` as `runtime/session.ts` drives it, then `end`.
//! - `synthetic_scenarios_match_upstream`: `tests/fixtures/tracker.json` (from `tests/fixtures/tracker-gen.mjs`):
//!   generated recitations with jumps, refrains, skipped ayahs, restarts, wrong words, chunking variants and options.
//!
//! Events compare as JSON: strings, booleans, nulls, keys, array lengths and order exactly; integers exactly; other
//! numbers within 1e-9 (the inputs are identical, so the arithmetic is too).

mod common;

use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use tilawa_engine::engine::events::WordRef;
use tilawa_engine::engine::evidence::{DecodedPhoneme, PhonemeEvidence};
use tilawa_engine::engine::reference::{AyahRef, PhraseAsset, ReferenceIndex};
use tilawa_engine::engine::tracker::{
    create_tracker, tracker_input, HypothesesSetting, Prior, PriorRange, Tracker, TrackerMode, TrackerOptions, TrackerPassage, TrackerRefinements, TRACKER_ACQUIRE_MS,
};

const TOLERANCE: f64 = 1e-9;

fn compare(got: &Value, want: &Value, path: &str) -> Result<(), String> {
    match (got, want) {
        (Value::Number(g), Value::Number(w)) => {
            let (g, w) = (g.as_f64().unwrap(), w.as_f64().unwrap());
            let whole = want.as_i64().is_some() || want.as_u64().is_some();
            let ok = if whole { g == w } else { (g - w).abs() <= TOLERANCE * w.abs().max(1.0) };
            if ok { Ok(()) } else { Err(format!("{path}: {g} vs {w}")) }
        }
        (Value::Array(g), Value::Array(w)) => {
            if g.len() != w.len() {
                return Err(format!("{path}: length {} vs {}", g.len(), w.len()));
            }
            for (i, (a, b)) in g.iter().zip(w).enumerate() {
                compare(a, b, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        (Value::Object(g), Value::Object(w)) => {
            let mut gk: Vec<&String> = g.keys().collect();
            let mut wk: Vec<&String> = w.keys().collect();
            gk.sort();
            wk.sort();
            if gk != wk {
                return Err(format!("{path}: keys {gk:?} vs {wk:?}"));
            }
            for (k, v) in g {
                compare(v, &w[k], &format!("{path}.{k}"))?;
            }
            Ok(())
        }
        _ if got == want => Ok(()),
        _ => Err(format!("{path}: {got} vs {want}")),
    }
}

fn to_values(events: Vec<tilawa_engine::engine::events::EngineEvent>) -> Vec<Value> {
    events.iter().map(|e| serde_json::to_value(e).unwrap()).collect()
}

fn word_ref(v: &Value) -> WordRef {
    serde_json::from_value(v.clone()).expect("a word ref")
}

fn passage_of(v: &Value) -> Option<TrackerPassage> {
    if v.is_null() {
        return None;
    }
    Some(TrackerPassage { from: word_ref(&v["from"]), to: word_ref(&v["to"]) })
}

/// How `runtime/session.ts` builds its tracker.
fn session_options(passage: Option<TrackerPassage>) -> TrackerOptions {
    TrackerOptions {
        mode: Some(if passage.is_some() { TrackerMode::Memorization } else { TrackerMode::Free }),
        phrases: Some(PhraseAsset::bundled()),
        acquire_ms: Some(TRACKER_ACQUIRE_MS),
        passage,
        ..Default::default()
    }
}

/// Pushes every cell through `tracker_input` + `push` and compares with `want_steps`, then `end` with `want_end`.
fn replay(index: &Arc<ReferenceIndex>, options: TrackerOptions, cells: &[PhonemeEvidence], want_steps: &[Value], want_end: &Value, what: &str, raw: bool) {
    // `tracker_input` takes the posteriors off (the session's way); `raw` pushes the cell as it is.
    assert_eq!(cells.len(), want_steps.len(), "{what}: cell count");
    let mut tracker: Tracker = create_tracker(Arc::clone(index), options);
    for (i, cell) in cells.iter().enumerate() {
        let got = to_values(tracker.push(&if raw { cell.clone() } else { tracker_input(cell) }).unwrap_or_else(|e| panic!("{what} cell {i}: {e}")));
        let want = want_steps[i].as_array().unwrap();
        if let Err(e) = compare(&Value::Array(got.clone()), &Value::Array(want.clone()), &format!("{what} cell {i}")) {
            panic!("{e}\n got: {}\nwant: {}", Value::Array(got), Value::Array(want.clone()));
        }
    }
    let got = to_values(tracker.end());
    if let Err(e) = compare(&Value::Array(got.clone()), want_end, &format!("{what} end")) {
        panic!("{e}\n got: {}\nwant: {}", Value::Array(got), want_end);
    }
}

#[test]
fn golden_steps_match_upstream() {
    let Some(index) = common::index_arc() else { return };
    let index = &index;
    let dir = common::golden_dir();
    let Ok(read) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: golden dir {} is absent", dir.display());
        return;
    };
    let mut names: Vec<String> = read
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter_map(|n| n.strip_suffix(".steps.json").map(str::to_string))
        .collect();
    names.sort();
    if names.is_empty() {
        eprintln!("skipped: no *.steps.json in {}", dir.display());
        return;
    }
    let mut cells_total = 0;
    for name in &names {
        let (Some(golden), Some(steps)) = (common::golden(name), common::golden(&format!("{name}.steps"))) else { continue };
        let cells = common::evidence_of(&golden);
        let want_steps: Vec<Value> = steps["steps"].as_array().unwrap().iter().map(|s| s["tracker"].clone()).collect();
        let passage = passage_of(&steps["declared"]);
        replay(index, session_options(passage), &cells, &want_steps, &steps["end"]["tracker"], name, false);
        cells_total += cells.len();
    }
    eprintln!("tracker steps: {} runs, {} cells identical", names.len(), cells_total);
}

fn options_of(v: &Value, passage: Option<TrackerPassage>) -> TrackerOptions {
    let mut o = session_options(passage);
    let Some(x) = v.as_object() else { return o };
    if let Some(m) = x.get("acquireMs") {
        o.acquire_ms = m.as_f64();
    }
    if x.get("noPhrases").and_then(Value::as_bool) == Some(true) {
        o.phrases = None;
    }
    if let Some(n) = x.get("jumpPhonemes").and_then(Value::as_u64) {
        o.jump_phonemes = Some(n as usize);
    }
    if let Some(m) = x.get("mode").and_then(Value::as_str) {
        o.mode = Some(if m == "memorization" { TrackerMode::Memorization } else { TrackerMode::Free });
    }
    if x.get("trace").and_then(Value::as_bool) == Some(true) {
        o.trace = true;
    }
    if x.get("hypotheses").and_then(Value::as_bool) == Some(false) {
        o.hypotheses = Some(HypothesesSetting::Off);
    }
    if let Some(p) = x.get("prior") {
        o.prior = Some(Prior { surah: p["surah"].as_f64().unwrap(), ayah: p["ayah"].as_f64().unwrap(), weight: p["weight"].as_f64().unwrap() });
    }
    if let Some(p) = x.get("priorRange") {
        let ayah_ref = |v: &Value| AyahRef { surah: v["surah"].as_f64().unwrap(), ayah: if v["ayah"].as_f64().unwrap() >= 1e9 { f64::INFINITY } else { v["ayah"].as_f64().unwrap() } };
        o.prior_range = Some(PriorRange {
            ranges: p["ranges"].as_array().unwrap().iter().map(|r| (ayah_ref(&r["from"]), ayah_ref(&r["to"]))).collect(),
            weight: p["weight"].as_f64().unwrap(),
        });
    }
    if let Some(r) = x.get("refinements").and_then(Value::as_object) {
        let mut rf = TrackerRefinements::default();
        let flag = |k: &str, d: bool| r.get(k).and_then(Value::as_bool).unwrap_or(d);
        rf.declared_start = flag("declaredStart", true);
        rf.declared_lead_in = flag("declaredLeadIn", true);
        rf.declared_move = flag("declaredMove", true);
        rf.no_lost_before_lock = flag("noLostBeforeLock", true);
        rf.consonant_confirm = flag("consonantConfirm", true);
        rf.rival_hold = flag("rivalHold", true);
        rf.passage_window = flag("passageWindow", true);
        rf.restart_no_entry = flag("restartNoEntry", true);
        o.refinements = Some(rf);
    }
    o
}

#[test]
fn synthetic_scenarios_match_upstream() {
    let Some(index) = common::index_arc() else { return };
    let index = &index;
    let Some(f) = common::fixture("tracker.json") else { return };
    let cases = f["cases"].as_array().unwrap();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let cells_total = std::sync::atomic::AtomicUsize::new(0);
    // Scenarios are independent: replay them on every core (a debug build takes minutes on one).
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..std::thread::available_parallelism().map_or(2, |n| n.get()))
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(c) = cases.get(i) else { break };
                        let n = replay_case(index, c);
                        cells_total.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                    }
                })
            })
            .collect();
        for w in workers {
            if let Err(e) = w.join() {
                std::panic::resume_unwind(e);
            }
        }
    });
    eprintln!("tracker synthetic: {} scenarios, {} cells identical", cases.len(), cells_total.load(std::sync::atomic::Ordering::Relaxed));
}

/// One fixture scenario through the tracker; its cell count.
fn replay_case(index: &Arc<ReferenceIndex>, c: &Value) -> usize {
    let name = c["name"].as_str().unwrap();
    let frame_ms = c["frameMs"].as_f64().unwrap();
    let inventory = c["inventory"].as_str().unwrap();
    // cells: [decodedTo, [p, start, end, conf]...]
    let posteriors = c.get("posteriors").and_then(Value::as_array);
    let mut cells: Vec<PhonemeEvidence> = c["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cell| {
            let cell = cell.as_array().unwrap();
            let phonemes = cell[1..]
                .iter()
                .map(|p| DecodedPhoneme {
                    p: p[0].as_str().unwrap().to_string(),
                    start: p[1].as_i64().unwrap(),
                    end: p[2].as_i64().unwrap(),
                    conf: p[3].as_f64().unwrap(),
                    seam_insertions: None,
                })
                .collect();
            PhonemeEvidence {
                inventory: inventory.to_string(),
                frame_ms,
                phonemes,
                posteriors: None,
                heads: None,
                decoded_to: Some(cell[0].as_i64().unwrap()),
            }
        })
        .collect();
    if let Some(p) = posteriors {
        for (cell, p) in cells.iter_mut().zip(p) {
            cell.posteriors = Some(serde_json::from_value(p.clone()).expect("posteriors"));
        }
    }
    // steps: [[cell, events]...], the cells that returned events.
    let mut steps: Vec<Value> = vec![Value::Array(Vec::new()); cells.len()];
    for st in c["steps"].as_array().unwrap() {
        steps[st[0].as_u64().unwrap() as usize] = st[1].clone();
    }
    let passage = passage_of(&c["passage"]);
    replay(index, options_of(&c["options"], passage), &cells, &steps, &c["end"], name, posteriors.is_some());
    cells.len()
}

/// Time per `push` on the longest golden (run with `--release -- --nocapture` for the figures in the port report).
#[test]
fn push_time_on_the_longest_golden() {
    let Some(index) = common::index_arc() else { return };
    let index = &index;
    let dir = common::golden_dir();
    let Ok(read) = std::fs::read_dir(&dir) else { return };
    let mut best: Option<(usize, String)> = None;
    for e in read.filter_map(|e| e.ok()) {
        let n = e.file_name().to_string_lossy().to_string();
        let Some(name) = n.strip_suffix(".steps.json") else { continue };
        let Some(g) = common::golden(name) else { continue };
        let len = g["evidence"].as_array().map_or(0, Vec::len);
        if best.as_ref().is_none_or(|b| len > b.0) {
            best = Some((len, name.to_string()));
        }
    }
    let Some((len, name)) = best else { return };
    let golden = common::golden(&name).unwrap();
    let steps = common::golden(&format!("{name}.steps")).unwrap();
    let cells = common::evidence_of(&golden);
    let mut tracker = create_tracker(Arc::clone(index), session_options(passage_of(&steps["declared"])));
    let (mut total, mut worst) = (0.0f64, 0.0f64);
    for cell in &cells {
        let input = tracker_input(cell);
        let t = Instant::now();
        tracker.push(&input).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        total += ms;
        worst = worst.max(ms);
    }
    eprintln!("push time on {name} ({len} cells): mean {:.3} ms, worst {:.3} ms", total / len as f64, worst);
}
