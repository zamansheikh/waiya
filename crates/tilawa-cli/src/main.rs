//! `tilawa bench <model dir> [--calls N] [--threads T] [--dump out.json]`
//! `tilawa evidence <clip.wav> <out.json> [--model <dir>] [--chunk N]`
//! `tilawa run <clip.wav | run.json> <out.json> [--passage S:A-B] [--model <dir>] [--reference <ref-v3.json>] [--chunk N]`
//!
//! `run` does what parity/upstream-run.mjs does with upstream's engine: the whole session on a clip (or a replay of a
//! run's recorded evidence), writing `{passage, evidence, returned, subscribed, mistakes}` for
//! `node parity/compare-runs.mjs <golden> <out>`, and `heardFrom`: for each position event, the first word the reciter was
//! heard saying in its run (`tilawa_engine::lookback`, not upstream's).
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
    if args.first().map(String::as_str) == Some("run") {
        return run_session(&args);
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

fn run_session(args: &[String]) -> Result<()> {
    use std::sync::Arc;
    use tilawa_engine::engine::events::{EngineEvent, WordRef};
    use tilawa_engine::engine::evidence::PhonemeEvidence;
    use tilawa_engine::engine::reference::{load_reference_index, PhraseAsset, ReferenceAssetV3};
    use tilawa_engine::runtime::session::{create_engine, EngineOptions, MemorizationPassage, Session, SessionPolicy};
    use tilawa_engine::runtime::wav::decode_wav;
    use tilawa_ort::SharedOrt;

    let (Some(input), Some(out)) = (args.get(1), args.get(2)) else {
        return Err("usage: tilawa run <clip.wav | run.json> <out.json> [--passage S:A-B] [--model <dir>] [--reference <ref-v3.json>] [--chunk N]".into());
    };
    let dir = flag(args, "--model").map_or_else(default_model_dir, PathBuf::from);
    let reference = flag(args, "--reference").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../parity/node_modules/@tilawa/core/assets/ref-v3.json"),
        PathBuf::from,
    );
    let chunk: usize = flag(args, "--chunk").map_or(Ok(1600), |v| v.parse())?;
    let passage = match flag(args, "--passage") {
        None => None,
        Some(p) => {
            let (s, r) = p.split_once(':').ok_or("--passage S:A-B")?;
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            Some(MemorizationPassage { surah: s.parse()?, from_ayah: a.parse()?, to_ayah: b.parse()? })
        }
    };

    tilawa_ort::init(&runtime_library()?)?;
    let manifest = ModelManifest::from_json(&fs::read_to_string(dir.join("manifest.json"))?)?;
    let backend = SharedOrt::new(OrtBackend::from_file(&dir.join(&manifest.file), 1)?);
    let asset: ReferenceAssetV3 = serde_json::from_str(&fs::read_to_string(&reference)?)?;
    let index = Arc::new(load_reference_index(&asset).map_err(|e| format!("{e:?}"))?);
    let engine = create_engine(EngineOptions {
        reference: index,
        phrases: Some(PhraseAsset::bundled()),
        manifest,
        backend: Box::new(move || Box::new(backend.clone())),
        record_evidence: true,
    })?;
    let mut session = match passage {
        Some(p) => engine.start_memorization(p, SessionPolicy::default())?,
        None => engine.start_free_recitation(SessionPolicy::default()),
    };
    let started = Instant::now();
    let mut returned: Vec<EngineEvent> = Vec::new();
    // Per position event, the first word the reciter was heard saying in its run (the app's; upstream has no such thing).
    let mut heard_from: Vec<Option<WordRef>> = Vec::new();
    let mut take = |session: &mut Session, events: Vec<EngineEvent>| {
        for e in &events {
            if let EngineEvent::Position(p) = e {
                heard_from.push(session.heard_from(p));
            }
        }
        returned.extend(events);
    };
    if input.ends_with(".json") {
        let run: serde_json::Value = serde_json::from_str(&fs::read_to_string(input)?)?;
        let cells: Vec<PhonemeEvidence> = serde_json::from_value(run["evidence"].clone())?;
        for e in &cells {
            let events = session.push_evidence(e)?;
            take(&mut session, events);
        }
        let events = session.end_evidence()?;
        take(&mut session, events);
    } else {
        let clip = decode_wav(&fs::read(input)?)?;
        for piece in clip.samples.chunks(chunk) {
            let events = session.push_audio(piece, clip.sample_rate)?;
            take(&mut session, events);
        }
        let events = session.end()?;
        take(&mut session, events);
    }
    let elapsed = started.elapsed().as_secs_f64();
    let mut subscribed = vec![EngineEvent::Capabilities(session.capabilities.clone())];
    subscribed.extend(returned.iter().cloned());
    let mistakes = session.mistakes();
    let json = serde_json::json!({
        "passage": passage.map(|p| serde_json::json!({ "surah": p.surah, "fromAyah": p.from_ayah, "toAyah": p.to_ayah })),
        "evidence": session.evidence(),
        "returned": returned,
        "heardFrom": heard_from,
        "subscribed": subscribed,
        "mistakes": mistakes.iter().cloned().map(EngineEvent::Checker).collect::<Vec<_>>(),
    });
    fs::write(out, serde_json::to_string(&json)?)?;
    let confirmed: Vec<String> = mistakes
        .iter()
        .map(|m| {
            let class = serde_json::to_value(m.error_class).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
            format!("{class}@{}:{}:{}", m.location.surah, m.location.ayah, m.location.word)
        })
        .collect();
    println!("{input}: {} events, {} mistakes [{}] in {elapsed:.2} s", returned.len(), mistakes.len(), confirmed.join(", "));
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
