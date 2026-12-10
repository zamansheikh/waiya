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

/// An audio file decoded to mono 16-bit little-endian PCM (the format `Recitation::push_pcm16` takes).
pub struct DecodedAudio {
    pub pcm16: Vec<u8>,
    pub sample_rate: u32,
}

/// Decodes an audio file (MP3) to mono PCM, for playing a recorded recitation through the engine (the in-app demo).
pub fn decode_audio_file(path: String) -> anyhow::Result<DecodedAudio> {
    use anyhow::{anyhow, Context};
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as AudioError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(&path).with_context(|| format!("opening {path}"))?;
    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(&path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, MediaSourceStream::new(Box::new(file), Default::default()), &FormatOptions::default(), &MetadataOptions::default())
        .with_context(|| format!("reading {path}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| anyhow!("{path} has no audio track"))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut pcm16 = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(AudioError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged frame: skip it, as players do.
            Err(AudioError::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        sample_rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            pcm16.extend_from_slice(&((mono.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
    }
    if sample_rate == 0 || pcm16.is_empty() {
        return Err(anyhow!("{path} decoded to no audio"));
    }
    Ok(DecodedAudio { pcm16, sample_rate })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_an_everyayah_mp3_like_ffmpeg() {
        // parity/fetch-clips.sh keeps the MP3s it joins; skip without them.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../parity/clips/mp3/Alafasy_128kbps_001002.mp3");
        if !std::path::Path::new(path).exists() {
            eprintln!("skipped: {path} is absent");
            return;
        }
        let d = decode_audio_file(path.to_owned()).unwrap();
        assert_eq!(d.sample_rate, 44_100);
        // ffprobe: 5.53 s; MP3 frames pad a little at either end.
        let seconds = d.pcm16.len() as f64 / 2.0 / 44_100.0;
        assert!((seconds - 5.53).abs() < 0.1, "{seconds} s");
    }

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
