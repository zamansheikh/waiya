//! `tilawa bench <model dir> [--calls N] [--threads T] [--dump out.json]`
//! `tilawa evidence <clip.wav> <out.json> [--model <dir>] [--chunk N]`
//!
//! `evidence` runs the listener and the session's evidence grid on a clip and writes `{"evidence": [...cells]}`, the
//! engine's input, to compare with upstream's (`node parity/compare-runs.mjs <golden> <out> --part evidence`).
//!
//! Streams deterministic input through the model with ONNX Runtime and prints how long each call takes. `--dump`
//! writes the first calls' `log_probs` and a checksum, to compare with `parity/infer.mjs` (the same input through
//! onnxruntime-node). The runtime library comes from `ORT_DYLIB_PATH`, or `.ort/` (tools/fetch-ort.sh).

use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{env, fs, process};

use tilawa_engine::bench;
use tilawa_engine::runtime::model::ModelManifest;
use tilawa_ort::OrtBackend;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("evidence") {
        return evidence(&args);
    }
    let (Some("bench"), Some(dir)) = (args.first().map(String::as_str), args.get(1)) else {
        return Err("usage: tilawa bench <model dir> [--calls N] [--threads T] [--dump out.json]".into());
    };
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let calls: usize = flag("--calls").map_or(Ok(50), |v| v.parse())?;
    let threads: usize = flag("--threads").map_or(Ok(1), |v| v.parse())?;

    tilawa_ort::init(&runtime_library()?)?;
    let dir = Path::new(dir);
    let manifest = ModelManifest::from_json(&fs::read_to_string(dir.join("manifest.json"))?)?;
    let started = Instant::now();
    let mut backend = OrtBackend::from_file(&dir.join(&manifest.file), threads)?;
    let load_ms = started.elapsed().as_secs_f64() * 1000.0;
    let run = bench::stream(&mut backend, &manifest, calls, 3)?;

    println!("model      {} ({} threads)", manifest.id, threads);
    println!("load       {load_ms:.0} ms");
    println!("first call {:.1} ms", run.call_ms[0]);
    println!("per call   median {:.1} ms, p95 {:.1} ms, over {} calls", run.median_ms(), run.p95_ms(), calls);
    println!("real time  {:.3} (each call covers {} ms of audio)", run.real_time_factor(&manifest), manifest.shift_ms());
    println!("checksum   {:.4}", run.last_checksum);

    if let Some(out) = flag("--dump") {
        let json = serde_json::json!({ "calls": calls, "logProbs": run.log_probs, "lastChecksum": run.last_checksum });
        fs::write(&out, serde_json::to_string(&json)?)?;
        println!("wrote      {out}");
    }
    Ok(())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn default_model_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models/lite")
}

fn evidence(args: &[String]) -> Result<()> {
    use tilawa_engine::runtime::listener::{Listener, ListenerOptions};
    use tilawa_engine::runtime::session::EvidenceGrid;
    use tilawa_engine::runtime::wav::decode_wav;

    let (Some(wav), Some(out)) = (args.get(1), args.get(2)) else {
        return Err("usage: tilawa evidence <clip.wav> <out.json> [--model <dir>] [--chunk N]".into());
    };
    let dir = flag(args, "--model").map_or_else(default_model_dir, PathBuf::from);
    let chunk: usize = flag(args, "--chunk").map_or(Ok(1600), |v| v.parse())?;
    tilawa_ort::init(&runtime_library()?)?;
    let manifest = ModelManifest::from_json(&fs::read_to_string(dir.join("manifest.json"))?)?;
    let backend = OrtBackend::from_file(&dir.join(&manifest.file), 1)?;
    let frame_ms = f64::from(manifest.frame_ms);
    let mut listener = Listener::new(Box::new(backend), manifest, ListenerOptions { posteriors: true, ..Default::default() });
    let mut grid = EvidenceGrid::new(frame_ms);
    let clip = decode_wav(&fs::read(wav)?)?;
    let started = Instant::now();
    let mut cells = Vec::new();
    for piece in clip.samples.chunks(chunk) {
        if let Some(e) = listener.push(piece, clip.sample_rate)? {
            grid.add(&e);
        }
        cells.extend(grid.ready(Some(listener.decoded())));
    }
    if let Some(e) = listener.end()? {
        grid.add(&e);
    }
    cells.extend(grid.rest());
    let secs = clip.samples.len() as f64 / f64::from(clip.sample_rate);
    fs::write(out, serde_json::to_string(&serde_json::json!({ "evidence": cells }))?)?;
    println!("{wav}: {} cells from {secs:.1} s of audio in {:.2} s", cells.len(), started.elapsed().as_secs_f64());
    Ok(())
}

fn runtime_library() -> Result<String> {
    if let Ok(path) = env::var("ORT_DYLIB_PATH") {
        return Ok(path);
    }
    let beside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.ort/libonnxruntime.1.30.0.dylib");
    if beside.is_file() {
        return Ok(beside.to_string_lossy().into_owned());
    }
    Err("no ONNX Runtime library: run tools/fetch-ort.sh or set ORT_DYLIB_PATH".into())
}
