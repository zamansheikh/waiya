//! Function-level parity with upstream's compiled JS for `align`, `fuzzy`, `ctc` and the tracker helpers. The fixtures
//! come from `tests/fixtures/gen.mjs`.

mod common;

use std::sync::Arc;

use common::*;
use serde_json::{json, Value};
use tilawa_engine::engine::align::align;
use tilawa_engine::engine::ctc::{ctc_nll, PosteriorFrames};
use tilawa_engine::engine::fuzzy::*;
use tilawa_engine::engine::tracker::*;

#[test]
fn align_matches_upstream() {
    let Some(f) = fixture("align.json") else { return };
    let cases = f.as_array().unwrap();
    assert!(cases.len() > 100);
    for (i, c) in cases.iter().enumerate() {
        let ops = align(&chars(&c["ref"]), &chars(&c["obs"]));
        assert_eq!(serde_json::to_value(&ops).unwrap(), c["ops"], "case {i}");
    }
}

#[test]
fn fuzzy_costs_match_upstream() {
    let Some(f) = fixture("fuzzy.json") else { return };
    assert_eq!(num(&f["consts"]["UNIT"]), UNIT);
    assert_eq!(num(&f["consts"]["MID_WORD_START"]), MID_WORD_START);
    for t in f["subCosts"].as_array().unwrap() {
        let (a, b) = (chars(&t[0])[0], chars(&t[1])[0]);
        assert_eq!(sub_cost(a, b), num(&t[2]), "subCost({a}, {b})");
    }
    for c in f["indel"].as_array().unwrap() {
        let r = chars(&c["ref"]);
        let at = usize_of(&c["at"]);
        let p = chars(&c["p"])[0];
        let end = c.get("end").map(usize_of);
        assert_eq!(insertion_cost(&r, at, p, end), num(&c["ins"]), "insertionCost {c}");
        if let Some(d) = c.get("delAt") {
            assert_eq!(deletion_cost(&r, usize_of(d)), num(&c["del"]), "deletionCost {c}");
        }
    }
    for c in f["collapse"].as_array().unwrap() {
        assert_eq!(chars_to_string(&collapse_held(&chars(&c["tokens"]))), c["out"].as_str().unwrap());
    }
    for t in f["held"].as_array().unwrap() {
        assert_eq!(is_held(chars(&t[0])[0]), t[1].as_bool().unwrap(), "isHeld {t}");
    }
    for t in f["consonants"].as_array().unwrap() {
        assert_eq!(is_consonant(chars(&t[0])[0]), t[1].as_bool().unwrap(), "CONSONANTS.has {t}");
    }
}

#[test]
fn align_substring_matches_upstream() {
    let Some(f) = fixture("fuzzy.json") else { return };
    let mut nulls = 0;
    for (i, c) in f["alignSub"].as_array().unwrap().iter().enumerate() {
        let r = chars(&c["ref"]);
        let starts: Vec<usize> = c["starts"].as_array().unwrap().iter().map(usize_of).collect();
        let conf: Option<Vec<f64>> = c["conf"].as_array().map(|a| a.iter().map(num).collect());
        let got = align_substring(
            &r,
            usize_of(&c["lo"]),
            usize_of(&c["hi"]),
            &chars(&c["obs"]),
            |o| starts.contains(&o),
            &AlignOptions { conf: conf.as_deref(), strict_start: c["strictStart"].as_bool().unwrap() },
        );
        match (&got, &c["result"]) {
            (None, Value::Null) => nulls += 1,
            (Some(g), want) if !want.is_null() => {
                assert_eq!((g.start, g.end), (usize_of(&want["start"]), usize_of(&want["end"])), "case {i}");
                assert_eq!(g.cost, num(&want["cost"]), "case {i} cost");
                assert_eq!(g.per, num(&want["per"]), "case {i} per");
                assert_eq!(serde_json::to_value(&g.path).unwrap(), want["path"], "case {i} path");
            }
            (g, want) => panic!("case {i}: {g:?} vs {want}"),
        }
    }
    eprintln!("{nulls} null alignments");
}

#[test]
fn growing_fit_matches_upstream() {
    let Some(f) = fixture("fuzzy.json") else { return };
    for (i, c) in f["growing"].as_array().unwrap().iter().enumerate() {
        let r: Arc<[char]> = chars(&c["ref"]).into();
        let mut g = growing_fit(r, usize_of(&c["lo"]), usize_of(&c["hi"]));
        let costs = c["costs"].as_array().unwrap();
        let cost_of = |v: &Value| if v.is_null() { None } else { Some(num(v)) };
        assert_eq!(g.cost(), cost_of(&costs[0]), "case {i} start");
        for (k, p) in chars(&c["obs"]).into_iter().enumerate() {
            g.push(p);
            assert_eq!(g.cost(), cost_of(&costs[k + 1]), "case {i} push {k}");
        }
        assert_eq!(g.heard(), usize_of(&c["heard"]));
    }
}

#[test]
fn fit_bounds_matches_upstream() {
    let Some(f) = fixture("fuzzy.json") else { return };
    let mut found = 0;
    for (i, c) in f["bounds"].as_array().unwrap().iter().enumerate() {
        let r = chars(&c["ref"]);
        let l = usize_of(&c["L"]);
        let starts: Vec<usize> = c["starts"].as_array().unwrap().iter().map(usize_of).collect();
        let end = |s: usize| (s + l).min(r.len());
        let got = fit_bounds(&r, &starts, &end, &chars(&c["obs"]), num(&c["bar"]));
        let want = c["result"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "case {i}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!((g.start, g.bound), (usize_of(&w["start"]), num(&w["bound"])), "case {i}");
        }
        found += want.len();
    }
    assert!(found > 0);
}

#[test]
fn ctc_on_golden_posteriors_matches_upstream() {
    let Some(f) = fixture("ctc.json") else { return };
    for g in f["goldens"].as_array().unwrap() {
        let name = g["golden"].as_str().unwrap();
        let Some(gold) = golden(name) else { continue };
        let size = usize_of(&g["size"]);
        let mut pf = PosteriorFrames::new(size, Some(usize_of(&g["boundaryId"])));
        for c in evidence_of(&gold) {
            if let Some(p) = &c.posteriors {
                pf.append(p).unwrap();
            }
        }
        assert_eq!((pf.start_frame(), pf.end_frame()), (i64_of(&g["startFrame"]), i64_of(&g["endFrame"])));
        for r in g["rows"].as_array().unwrap() {
            let frame = i64_of(&r["frame"]);
            let row = pf.row(frame);
            let want = r["row"].as_array().unwrap();
            assert_eq!(row.len(), want.len());
            for (i, (a, b)) in row.iter().zip(want).enumerate() {
                assert_close(*a, num(b), 1e-12, &format!("{name} row {frame}[{i}]"));
            }
            let listed: Vec<usize> = (0..=size).filter(|&id| pf.lists(frame, id)).collect();
            assert_eq!(json!(listed), r["lists"], "{name} lists({frame})");
        }
        let run = |c: &Value, pf: &PosteriorFrames| {
            let labels: Vec<usize> = c["labels"].as_array().unwrap().iter().map(usize_of).collect();
            let repeats: Option<Vec<(i64, i64)>> = c.get("repeats").and_then(|r| r.as_array()).map(|a| a.iter().map(|p| (i64_of(&p[0]), i64_of(&p[1]))).collect());
            let cut = c.get("cut").and_then(|r| r.as_array()).map(|p| (i64_of(&p[0]), i64_of(&p[1])));
            pf.nll(&labels, i64_of(&c["from"]), i64_of(&c["to"]), repeats.as_deref(), cut)
        };
        for (i, c) in g["cases"].as_array().unwrap().iter().enumerate() {
            assert_close(run(c, &pf), num(&c["nll"]), 1e-12, &format!("{name} nll case {i}"));
        }
        pf.drop_before(i64_of(&g["dropBefore"]));
        assert_eq!((pf.start_frame(), pf.end_frame()), (i64_of(&g["after"]["startFrame"]), i64_of(&g["after"]["endFrame"])));
        for (i, c) in g["after"]["cases"].as_array().unwrap().iter().enumerate() {
            assert_close(run(c, &pf), num(&c["nll"]), 1e-12, &format!("{name} nll after drop {i}"));
        }
    }
}

#[test]
fn ctc_nll_over_dense_rows_matches_upstream() {
    let Some(f) = fixture("ctc.json") else { return };
    for (i, c) in f["dense"].as_array().unwrap().iter().enumerate() {
        let rows: Vec<Vec<f64>> = c["rows"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(num).collect()).collect();
        let labels: Vec<usize> = c["labels"].as_array().unwrap().iter().map(usize_of).collect();
        let got = ctc_nll(|f| &rows[f as usize], &labels, i64_of(&c["from"]), i64_of(&c["to"]), None, None);
        assert_close(got, num(&c["nll"]), 1e-12, &format!("dense case {i}"));
    }
}

#[test]
fn tracker_helpers_match_upstream() {
    let Some(f) = fixture("tracker_helpers.json") else { return };
    let consts = f["consts"].as_array().unwrap();
    assert_eq!((MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE), (num(&consts[0]), num(&consts[1]), num(&consts[2])));
    for m in f["margin"].as_array().unwrap() {
        assert_eq!(commit_margin(num(&m[0]), num(&m[1]), num(&m[2])), num(&m[3]), "commitMargin {m}");
    }
    for a in f["anchor"].as_array().unwrap() {
        let got = anchor_fit_cost(&chars(&a["reference"]), &chars(&a["heard"]));
        assert_eq!(got, if a["v"].is_null() { None } else { Some(num(&a["v"])) }, "anchorFitCost {a}");
    }
    let mut explained = 0;
    for (i, c) in f["fits"].as_array().unwrap().iter().enumerate() {
        let args: Vec<f64> = c["args"].as_array().unwrap().iter().map(num).collect();
        let (mc, ms, ss) = if args.is_empty() { (MISFIT_MAX_COST, COMMIT_MIN_SEPARATION, COMMIT_SEPARATION_SCALE) } else { (args[0], args[1], args[2]) };
        let issue = issue_drop_fit(&chars(&c["written"]), &chars(&c["edited"]), &chars(&c["heard"]), mc, ms, ss);
        let ins = insertion_drop_fit(&chars(&c["written"]), &chars(&c["heard"]), &chars(&c["kept"]), mc, ms, ss);
        for (got, want, what) in [(issue, &c["issue"], "issueDropFit"), (ins, &c["insertion"], "insertionDropFit")] {
            match (got, want) {
                (None, Value::Null) => {}
                (Some(g), w) if !w.is_null() => {
                    assert_eq!(g.n, usize_of(&w["n"]), "{what} {i}");
                    for (a, b, k) in [(g.unedited, "unedited"), (g.edited, "edited"), (g.gain, "gain"), (g.margin, "margin")].map(|(a, k)| (a, num(&w[k]), k)) {
                        assert_eq!(a, b, "{what} {i} {k}");
                    }
                    assert_eq!(g.explains, w["explains"].as_bool().unwrap(), "{what} {i}");
                    explained += g.explains as usize;
                }
                (g, w) => panic!("{what} {i}: {g:?} vs {w}"),
            }
        }
    }
    eprintln!("{explained} fits explain");
}
