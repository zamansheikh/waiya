//! Microphone audio reaching Rust. The app records 16-bit PCM (the `record` package) and pushes each chunk here; in
//! phase 1 the same chunks go to the listener (upstream `session.pushAudio(samples, sampleRate)`). For now a probe
//! counts what arrives, so phase 0 can show the pipe works at the right rate.

use std::time::Instant;

use flutter_rust_bridge::frb;

/// Little-endian 16-bit PCM as the floats upstream's listener takes (-1..1).
pub(crate) fn pcm16le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

/// Counts the audio pushed into it.
#[frb(opaque)]
pub struct MicProbe {
    sample_rate: u32,
    samples: u64,
    chunks: u64,
    started: Option<Instant>,
    last_rms_db: f64,
}

/// What a probe has received so far.
pub struct MicStats {
    pub chunks: u64,
    /// Seconds of audio received, from the sample count.
    pub audio_seconds: f64,
    /// Seconds since the first chunk arrived. Close to `audio_seconds` when audio arrives at the rate it's recorded.
    pub wall_seconds: f64,
    /// Loudness of the last chunk, in dB below full scale (-100 for silence).
    pub last_rms_db: f64,
}

impl MicProbe {
    #[frb(sync)]
    pub fn new(sample_rate: u32) -> MicProbe {
        MicProbe { sample_rate, samples: 0, chunks: 0, started: None, last_rms_db: -100.0 }
    }

    /// One chunk of little-endian 16-bit mono PCM, as the recorder hands it over.
    #[frb(sync)]
    pub fn push_pcm16(&mut self, bytes: Vec<u8>) -> MicStats {
        self.started.get_or_insert_with(Instant::now);
        let samples = pcm16le_to_f32(&bytes);
        if !samples.is_empty() {
            let mean_sq = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / samples.len() as f64;
            self.last_rms_db = if mean_sq > 0.0 { (10.0 * mean_sq.log10()).max(-100.0) } else { -100.0 };
        }
        self.samples += samples.len() as u64;
        self.chunks += 1;
        self.stats()
    }

    #[frb(sync)]
    pub fn stats(&self) -> MicStats {
        MicStats {
            chunks: self.chunks,
            audio_seconds: self.samples as f64 / f64::from(self.sample_rate),
            wall_seconds: self.started.map_or(0.0, |s| s.elapsed().as_secs_f64()),
            last_rms_db: self.last_rms_db,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_pcm16_to_floats() {
        let bytes = [0x00, 0x80, 0xff, 0x7f, 0x00, 0x00, 0x00, 0x40];
        assert_eq!(pcm16le_to_f32(&bytes), [-1.0, 32767.0 / 32768.0, 0.0, 0.5]);
    }

    #[test]
    fn counts_seconds_and_loudness() {
        let mut p = MicProbe::new(16_000);
        // 0.1 s of a full-scale square wave: 0 dB.
        let chunk: Vec<u8> = (0..1600).flat_map(|i| if i % 2 == 0 { 32767i16 } else { -32768 }.to_le_bytes()).collect();
        let s = p.push_pcm16(chunk);
        assert!((s.audio_seconds - 0.1).abs() < 1e-9);
        assert!(s.last_rms_db > -0.01);
        assert_eq!(p.push_pcm16(vec![0; 3200]).last_rms_db, -100.0);
    }
}
