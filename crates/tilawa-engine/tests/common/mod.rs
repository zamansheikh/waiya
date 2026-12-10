//! Shared helpers of the parity tests: fixtures written by `tests/fixtures/gen.mjs`, the recorded upstream runs and the
//! reference asset. Anything that is not there makes its test skip (printing why), never fail.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;
use tilawa_engine::engine::evidence::PhonemeEvidence;
use tilawa_engine::engine::reference::{load_reference_index, ReferenceAssetV3, ReferenceIndex};

/// The repository root (this crate is `crates/tilawa-engine`). The recorded runs and the reference asset live under
/// its `parity/`; in a checkout without them (a git worktree, CI before `npm ci`), point the variables below at them.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn fixture(name: &str) -> Option<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    match std::fs::read_to_string(&path) {
        Ok(s) => Some(serde_json::from_str(&s).unwrap_or_else(|e| panic!("{}: {e}", path.display()))),
        Err(_) => {
            eprintln!("skipped: fixture {} is absent (run tests/fixtures/gen.mjs)", path.display());
            None
        }
    }
}

pub fn golden_dir() -> PathBuf {
    std::env::var_os("TILAWA_GOLDEN_DIR").map(PathBuf::from).unwrap_or_else(|| repo_root().join("parity/golden"))
}

pub fn golden(name: &str) -> Option<Value> {
    let path = golden_dir().join(format!("{name}.json"));
    match std::fs::read_to_string(&path) {
        Ok(s) => Some(serde_json::from_str(&s).unwrap()),
        Err(_) => {
            eprintln!("skipped: golden {} is absent", path.display());
            None
        }
    }
}

pub fn evidence_of(golden: &Value) -> Vec<PhonemeEvidence> {
    golden["evidence"].as_array().unwrap().iter().map(|c| serde_json::from_value(c.clone()).expect("evidence chunk")).collect()
}

pub fn ref_path() -> PathBuf {
    std::env::var_os("TILAWA_REF_V3")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("parity/node_modules/@tilawa/core/assets/ref-v3.json"))
}

/// The real `ref-v3` index, loaded once.
pub fn index() -> Option<&'static ReferenceIndex> {
    index_arc_ref().as_deref()
}

/// The same index, shared (the checker owns an `Arc`).
pub fn index_arc() -> Option<std::sync::Arc<ReferenceIndex>> {
    index_arc_ref().clone()
}

fn index_arc_ref() -> &'static Option<std::sync::Arc<ReferenceIndex>> {
    static INDEX: OnceLock<Option<std::sync::Arc<ReferenceIndex>>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let path = ref_path();
            let Ok(text) = std::fs::read_to_string(&path) else {
                eprintln!("skipped: reference asset {} is absent (set TILAWA_REF_V3)", path.display());
                return None;
            };
            let asset: ReferenceAssetV3 = serde_json::from_str(&text).expect("ref-v3.json");
            Some(std::sync::Arc::new(load_reference_index(&asset).expect("index")))
        })
}

/// A JSON number, or one of the strings the generator writes for non-finite values.
pub fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap(),
        Value::String(s) => match s.as_str() {
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            "NaN" => f64::NAN,
            other => panic!("not a number: {other}"),
        },
        other => panic!("not a number: {other}"),
    }
}

pub fn chars(v: &Value) -> Vec<char> {
    v.as_str().unwrap_or_else(|| panic!("not a string: {v}")).chars().collect()
}

pub fn usize_of(v: &Value) -> usize {
    v.as_u64().unwrap_or_else(|| panic!("not an unsigned integer: {v}")) as usize
}

pub fn i64_of(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| panic!("not an integer: {v}"))
}

/// `a` equals `b`: exactly for strings and structure; numbers within `rel` (relative, with an absolute floor of `rel`);
/// non-finite numbers by kind.
pub fn close(a: f64, b: f64, rel: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= rel * b.abs().max(1.0)
}

pub fn assert_close(a: f64, b: f64, rel: f64, what: &str) {
    assert!(close(a, b, rel), "{what}: {a} vs {b} (tolerance {rel})");
}

/// Structural JSON equality where numbers compare by value within `rel` (so `3` equals `3.0`).
pub fn json_close(a: &Value, b: &Value, rel: f64, path: &str) {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) | (Value::Number(_), Value::String(_)) | (Value::String(_), Value::Number(_)) => {
            assert!(close(num(a), num(b), rel), "{path}: {a} vs {b}");
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{path}: length");
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                json_close(p, q, rel, &format!("{path}[{i}]"));
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            let kx: Vec<&String> = x.keys().collect();
            let ky: Vec<&String> = y.keys().collect();
            let mut sx = kx.clone();
            let mut sy = ky.clone();
            sx.sort();
            sy.sort();
            assert_eq!(sx, sy, "{path}: keys");
            for (k, v) in x {
                json_close(v, &y[k], rel, &format!("{path}.{k}"));
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}

/// FNV-1a over the UTF-16 units of `s`, as `gen.mjs` computes it.
pub fn fnv(s: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for u in s.encode_utf16() {
        h ^= u32::from(u);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

pub fn chars_to_string(c: &[char]) -> String {
    c.iter().collect()
}
