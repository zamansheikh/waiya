//! Upstream `src/runtime/wav.ts`: PCM WAV (8/16/24/32-bit int or 32-bit float) to mono float samples in [-1, 1].

#[derive(Debug, Clone)]
pub struct Wav {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

pub fn decode_wav(bytes: &[u8]) -> Result<Wav, String> {
    let tag = |o: usize| bytes.get(o..o + 4).map(|t| t.to_vec());
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    if tag(0).as_deref() != Some(b"RIFF") || tag(8).as_deref() != Some(b"WAVE") {
        return Err("Not a RIFF/WAVE file".into());
    }
    let (mut format, mut channels, mut sample_rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut o = 12;
    while o + 8 <= bytes.len() {
        let id = tag(o).unwrap_or_default();
        let size = u32_at(o + 4) as usize;
        let body = o + 8;
        if id == b"fmt " {
            format = u16_at(body);
            channels = u16_at(body + 2);
            sample_rate = u32_at(body + 4);
            bits = u16_at(body + 14);
            if format == 0xfffe {
                format = u16_at(body + 24);
            }
        } else if id == b"data" {
            let width = usize::from(bits / 8);
            let ch = usize::from(channels);
            let n = size.min(bytes.len() - body) / (width * ch);
            let read = |p: usize| -> f64 {
                if format == 3 {
                    f64::from(f32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]))
                } else if bits == 16 {
                    f64::from(i16::from_le_bytes([bytes[p], bytes[p + 1]])) / 32768.0
                } else if bits == 32 {
                    f64::from(i32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]])) / 2147483648.0
                } else if bits == 24 {
                    f64::from(i32::from(bytes[p]) | (i32::from(bytes[p + 1]) << 8) | (i32::from(bytes[p + 2] as i8) << 16)) / 8388608.0
                } else {
                    (f64::from(bytes[p]) - 128.0) / 128.0
                }
            };
            let mut samples = Vec::with_capacity(n);
            for i in 0..n {
                let mut s = 0.0;
                for c in 0..ch {
                    s += read(body + (i * ch + c) * width);
                }
                samples.push((s / f64::from(channels)) as f32);
            }
            return Ok(Wav { sample_rate, samples });
        }
        o = body + size + (size & 1);
    }
    Err("WAV has no data chunk".into())
}
