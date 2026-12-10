//! The runtime's signal path against upstream's compiled code on the same input (`tests/fixtures/runtime.json`, made by
//! `tests/fixtures/runtime-gen.mjs` from @tilawa/core 2.2.0).

use serde_json::Value;
use tilawa_engine::runtime::audio::{Resampler, Vad, VadOptions};
use tilawa_engine::runtime::fbank::Fbank;
use tilawa_engine::runtime::snr::SnrEstimator;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/runtime.json")).unwrap()
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

/// Splits `xs` in the fixture's repeating chunk sizes, as the generator did.
fn split<'a>(xs: &'a [f32], sizes: &[usize]) -> Vec<&'a [f32]> {
    let (mut out, mut i, mut c) = (Vec::new(), 0, 0);
    while i < xs.len() {
        let n = sizes[c % sizes.len()];
        out.push(&xs[i..(i + n).min(xs.len())]);
        i += n;
        c += 1;
    }
    out
}

fn sizes(f: &Value) -> Vec<usize> {
    f["chunks"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as usize).collect()
}

/// Largest absolute difference, after checking the lengths agree.
fn max_diff(got: &[f32], want: &[f32]) -> f64 {
    assert_eq!(got.len(), want.len(), "lengths differ");
    got.iter().zip(want).map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs()).fold(0.0, f64::max)
}

#[test]
fn fbank_matches_upstream() {
    let f = fixture();
    let speech = floats(&f["speech"]);
    let mut fbank = Fbank::default();
    let got: Vec<Vec<f32>> = split(&speech, &sizes(&f)).into_iter().flat_map(|c| fbank.push(c)).collect();
    let want: Vec<Vec<f32>> = f["frames"].as_array().unwrap().iter().map(floats).collect();
    assert_eq!(got.len(), want.len());
    let worst = got.iter().zip(&want).map(|(g, w)| max_diff(g, w)).fold(0.0, f64::max);
    // log-energies stored as f32; 1e-4 is well inside one f32 step for values of this size.
    assert!(worst < 1e-4, "fbank differs by {worst}");

    let mut snr = SnrEstimator::default();
    let snrs: Vec<f64> = want.iter().map(|frame| snr.push(frame)).collect();
    let want_snr: Vec<f64> = f["snrs"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
    let worst = snrs.iter().zip(&want_snr).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(worst < 1e-9, "snr differs by {worst}");
}

#[test]
fn resampler_matches_upstream_down_and_up() {
    let f = fixture();
    let synth = floats(&f["synth"]);
    let mut down = Resampler::new(44100, 16000);
    let mut got: Vec<f32> = split(&synth, &sizes(&f)).into_iter().flat_map(|c| down.push(c)).collect();
    got.extend(down.flush());
    let worst = max_diff(&got, &floats(&f["down"]));
    assert!(worst < 1e-6, "down differs by {worst}");

    let up_in = floats(&f["upIn"]);
    let mut up = Resampler::new(8000, 16000);
    let mut got: Vec<f32> = split(&up_in, &sizes(&f)).into_iter().flat_map(|c| up.push(c)).collect();
    got.extend(up.flush());
    let worst = max_diff(&got, &floats(&f["up"]));
    assert!(worst < 1e-6, "up differs by {worst}");
}

#[test]
fn vad_passes_the_same_audio() {
    let f = fixture();
    let speech = floats(&f["speech"]);
    let mut vad = Vad::new(VadOptions::default());
    let got: Vec<u64> = split(&speech, &sizes(&f)).into_iter().map(|c| vad.push(c).len() as u64).collect();
    let want: Vec<u64> = f["vadLengths"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
    assert_eq!(got, want);
}
