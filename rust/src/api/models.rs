//! Downloading a model on first launch: its manifest and ONNX graph from tilawa.dev, checked against the sha256 in
//! upstream's v3 registry (https://tilawa.dev/v3/manifest.json), into the app's own folder. Phase 1 replaces the table
//! below with a port of upstream's registry and `fetchModel` (budget, cache keys).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use flutter_rust_bridge::frb;
use sha2::{Digest, Sha256};

struct Tier {
    name: &'static str,
    id: &'static str,
    files: [(&'static str, u64, &'static str); 2],
}

const TIERS: [Tier; 2] = [
    Tier {
        name: "lite",
        id: "tilawa-v3-lite-c16-l256-int8",
        files: [
            ("manifest.json", 12_500, "4d1d829d57b9488701d7fe700f5e3ef7aa026df7c5053a7da1e67e62e5d840d1"),
            ("model.onnx", 24_869_045, "532f6195f75e4801ce4f99797de891debc5dc6bde27d9cfc4d9a8ab87409533a"),
        ],
    },
    Tier {
        name: "full",
        id: "tilawa-v3-full-c16-l256-int8",
        files: [
            ("manifest.json", 15_016, "f32d22f578146620486ce3a76525c77f5f268a5f77eb1eb315fde76a6cdbfd3d"),
            ("model.onnx", 68_114_094, "411d8e8b2767953c456bb0fe1daa937b7de8631f8e88e8fbed647c3b09c4f6b0"),
        ],
    },
];

const BASE: &str = "https://tilawa.dev/v3/models";

// The download under way, if there is one, for the app to draw.
static PROGRESS: Mutex<Option<DownloadProgress>> = Mutex::new(None);

/// How far along a download is.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadProgress {
    pub tier: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// A model on this phone.
pub struct ModelStatus {
    pub tier: String,
    /// Both files are here at their full size.
    pub ready: bool,
    /// The folder the files are in (or will be).
    pub dir: String,
    /// What a download fetches, in bytes.
    pub download_bytes: u64,
}

fn tier(name: &str) -> Result<&'static Tier> {
    TIERS.iter().find(|t| t.name == name).with_context(|| format!("no model tier called {name}"))
}

fn dir_of(app_dir: &str, t: &Tier) -> PathBuf {
    Path::new(app_dir).join("models").join(t.id).join("1")
}

/// Whether a tier is here. Files are checked by size, as upstream checks its cache; the sha256 was checked when they
/// were downloaded.
#[frb(sync)]
pub fn model_status(app_dir: String, tier_name: String) -> Result<ModelStatus> {
    let t = tier(&tier_name)?;
    let dir = dir_of(&app_dir, t);
    let ready = t.files.iter().all(|(f, bytes, _)| fs::metadata(dir.join(f)).is_ok_and(|m| m.len() == *bytes));
    Ok(ModelStatus {
        tier: t.name.to_owned(),
        ready,
        dir: dir.to_string_lossy().into_owned(),
        download_bytes: t.files.iter().map(|(_, b, _)| b).sum(),
    })
}

/// Downloads a tier's files that aren't here yet. Returns the folder they're in.
pub fn download_model(app_dir: String, tier_name: String) -> Result<String> {
    let t = tier(&tier_name)?;
    let dir = dir_of(&app_dir, t);
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let total: u64 = t.files.iter().map(|(_, b, _)| b).sum();
    let mut before = 0;
    let result = (|| {
        for (file, bytes, sha256) in t.files {
            let dest = dir.join(file);
            if !fs::metadata(&dest).is_ok_and(|m| m.len() == bytes) {
                fetch(&format!("{BASE}/{}/1/{file}", t.id), &dest, sha256, |done| {
                    set_progress(Some(DownloadProgress { tier: t.name.to_owned(), done_bytes: before + done, total_bytes: total }));
                })?;
            }
            before += bytes;
        }
        Ok(dir.to_string_lossy().into_owned())
    })();
    set_progress(None);
    result
}

/// The download under way, or None. Cheap enough to ask a few times a second.
#[frb(sync)]
pub fn download_progress() -> Option<DownloadProgress> {
    PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_progress(p: Option<DownloadProgress>) {
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

/// Streams `url` into `dest` through a `.part` file, and keeps it only if its sha256 matches.
fn fetch(url: &str, dest: &Path, sha256: &str, progress: impl Fn(u64)) -> Result<()> {
    // Without limits a stalled connection waits forever.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(900)))
        .build()
        .into();
    let response = agent.get(url).call().with_context(|| format!("downloading {url}"))?;
    let mut body = response.into_body().into_reader();
    let part = dest.with_extension("part");
    let mut file = File::create(&part).with_context(|| format!("creating {}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut piece = vec![0u8; 64 << 10];
    let mut done = 0u64;
    loop {
        let n = body.read(&mut piece).with_context(|| format!("downloading {url}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&piece[..n]);
        file.write_all(&piece[..n])?;
        done += n as u64;
        progress(done);
    }
    file.sync_all()?;
    drop(file);
    let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != sha256 {
        let _ = fs::remove_file(&part);
        bail!("{url} arrived damaged (sha256 {got}, expected {sha256})");
    }
    fs::rename(&part, dest)?;
    Ok(())
}
