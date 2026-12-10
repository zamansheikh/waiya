//! Upstream `src/runtime/session.ts`: the engine that runs the listener, tracker and checker on a session's audio.
//! So far the evidence grid; the engine itself follows with the tracker and checker ports.

use crate::engine::evidence::{DecodedPhoneme, PhonemeEvidence, TopKPosteriors};
use crate::engine::multihead::HeadsBuffer;
use crate::js;

struct Post {
    k: usize,
    start_frame: i64,
    ids: Vec<usize>,
    probs: Vec<f64>,
}

/// Upstream `evidenceGrid`: cuts an evidence stream into cells of `ms` audio by phoneme start, whatever chunks it
/// arrives in. A cell is ready once a phoneme from a later cell arrives or decoding has passed its end.
pub struct EvidenceGrid {
    ms: f64,
    held: Vec<DecodedPhoneme>,
    frame_ms: f64,
    inventory: String,
    post: Option<Post>,
    heads: HeadsBuffer,
}

impl EvidenceGrid {
    pub fn new(ms: f64) -> Self {
        Self { ms, held: Vec::new(), frame_ms: 0.0, inventory: String::new(), post: None, heads: HeadsBuffer::new() }
    }

    fn cell_of(&self, frame: i64) -> f64 {
        ((frame as f64 * self.frame_ms) / self.ms).floor()
    }

    fn cut(&mut self, n: usize, until: f64, decoded_to: Option<i64>) -> PhonemeEvidence {
        let mut e = PhonemeEvidence {
            inventory: self.inventory.clone(),
            frame_ms: self.frame_ms,
            phonemes: self.held.drain(..n).collect(),
            posteriors: None,
            heads: None,
            decoded_to,
        };
        if let Some(post) = self.post.as_mut() {
            let stored = post.start_frame as f64 + post.ids.len() as f64 / post.k as f64;
            let take = js::max(0.0, js::min(until, stored) - post.start_frame as f64) as i64;
            let count = (take as usize * post.k).min(post.ids.len());
            e.posteriors = Some(TopKPosteriors {
                k: post.k,
                start_frame: post.start_frame,
                n_frames: take,
                ids: post.ids.drain(..count).collect(),
                probs: post.probs.drain(..count).collect(),
            });
            post.start_frame += take;
            if self.heads.length() > 0 {
                e.heads = self.heads.take(take);
            }
        }
        e
    }

    pub fn add(&mut self, e: &PhonemeEvidence) {
        self.frame_ms = e.frame_ms;
        self.inventory.clone_from(&e.inventory);
        self.held.extend(e.phonemes.iter().cloned());
        if let Some(p) = &e.posteriors {
            let post = self.post.get_or_insert_with(|| Post { k: p.k, start_frame: p.start_frame, ids: Vec::new(), probs: Vec::new() });
            post.ids.extend_from_slice(&p.ids);
            post.probs.extend_from_slice(&p.probs);
        }
        if let Some(h) = &e.heads {
            self.heads.add(h);
        }
    }

    /// Complete cells; `decoded`: the first frame whose phonemes may still be coming, when the source knows it.
    pub fn ready(&mut self, decoded: Option<i64>) -> Vec<PhonemeEvidence> {
        let mut out = Vec::new();
        while !self.held.is_empty() {
            let c = self.cell_of(self.held[0].start);
            let n = self.held.iter().position(|p| self.cell_of(p.start) > c);
            if n.is_none() && !decoded.is_some_and(|d| self.cell_of(d) > c) {
                break;
            }
            let end = (((c + 1.0) * self.ms) / self.frame_ms).ceil() as i64;
            let (count, until) = match n {
                None => (self.held.len(), end as f64),
                Some(n) => (n, self.held[n].start as f64),
            };
            out.push(self.cut(count, until, Some(end)));
        }
        out
    }

    pub fn rest(&mut self) -> Vec<PhonemeEvidence> {
        let mut out = self.ready(None);
        if !self.held.is_empty() || self.post.as_ref().is_some_and(|p| !p.ids.is_empty()) {
            out.push(self.cut(self.held.len(), f64::INFINITY, None));
        }
        out
    }
}
