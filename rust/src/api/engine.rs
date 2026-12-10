//! What the app knows about the engine, and the phase 0 measurement (`docs/PLAN.md`). Sessions, audio and events
//! come in phase 1.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use anyhow::{anyhow, Context, Result};
use tilawa_engine::bench;
use tilawa_engine::runtime::model::ModelManifest;
use tilawa_ort::OrtBackend;

/// The engine port the app runs, and the upstream release it follows.
pub struct EngineInfo {
    /// This port's version.
    pub port_version: String,
    /// The `@tilawa/core` release the port follows.
    pub upstream_sdk: String,
    /// The upstream engine commit the port is checked against.
    pub upstream_commit: String,
}

#[flutter_rust_bridge::frb(sync)]
pub fn engine_info() -> EngineInfo {
    EngineInfo {
        port_version: tilawa_engine::VERSION.to_owned(),
        upstream_sdk: tilawa_engine::UPSTREAM_SDK_VERSION.to_owned(),
        upstream_commit: tilawa_engine::UPSTREAM_ENGINE_COMMIT.to_owned(),
    }
}

static RUNTIME: OnceLock<std::result::Result<(), String>> = OnceLock::new();

/// Points the engine at ONNX Runtime: `libonnxruntime.so` on Android, which ships in the app from the
/// onnxruntime-android AAR. On iOS it's linked in and the name is ignored. Only the first call counts.
#[flutter_rust_bridge::frb(sync)]
pub fn init_runtime(runtime_library: String) -> Result<()> {
    RUNTIME
        .get_or_init(|| tilawa_ort::init(&runtime_library).map_err(|e| e.to_string()))
        .clone()
        .map_err(|e| anyhow!("loading ONNX Runtime ({runtime_library}): {e}"))
}

/// What one benchmark measured. Times are in milliseconds.
pub struct BenchResult {
    pub model: String,
    pub threads: u32,
    pub calls: u32,
    pub load_ms: f64,
    pub first_call_ms: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    /// Median call time over the audio one call covers: under 1 keeps up with live audio.
    pub real_time_factor: f64,
    /// Audio one call covers.
    pub call_audio_ms: f64,
    /// Sum of the last call's float outputs; with one thread it matches the desktop's `tilawa bench`.
    pub checksum: f64,
}

/// Loads the model in `model_dir` and streams `calls` windows of deterministic input through it, carrying its states
/// from call to call (`tilawa_engine::bench`). Runs on a worker thread, never on the UI's.
pub fn bench_model(model_dir: String, calls: u32, threads: u32) -> Result<BenchResult> {
    let dir = Path::new(&model_dir);
    let manifest_path = dir.join("manifest.json");
    let json = std::fs::read_to_string(&manifest_path).with_context(|| format!("reading {}", manifest_path.display()))?;
    let manifest = ModelManifest::from_json(&json)?;
    let started = Instant::now();
    let mut backend = OrtBackend::from_file(&dir.join(&manifest.file), threads as usize).map_err(|e| anyhow!(e))?;
    let load_ms = started.elapsed().as_secs_f64() * 1000.0;
    let run = bench::stream(&mut backend, &manifest, calls as usize, 0).map_err(|e| anyhow!(e))?;
    Ok(BenchResult {
        model: manifest.id.clone(),
        threads,
        calls,
        load_ms,
        first_call_ms: run.call_ms[0],
        median_ms: run.median_ms(),
        p95_ms: run.p95_ms(),
        real_time_factor: run.real_time_factor(&manifest),
        call_audio_ms: manifest.shift_ms(),
        checksum: run.last_checksum,
    })
}

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
