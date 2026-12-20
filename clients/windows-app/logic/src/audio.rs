//! The microphone as the brain wants it: PCM16, 24 kHz, mono, little endian.
//! A Windows input device gives whatever it likes (44.1 or 48 kHz, stereo,
//! f32 or i16), so every chunk goes through one converter that keeps its state
//! between chunks. Pure arithmetic: tested here, used by the capture thread.

pub const OUT_RATE: u32 = 24_000;
/// A chunk this size is about 100 ms: small enough for a quick start, big
/// enough not to flood the socket with tiny frames.
pub const CHUNK_BYTES: usize = 4_800;
/// The brain refuses a recording longer than 120 s; stop a little before.
pub const MAX_TALK_SECS: u64 = 110;

/// Box-filter resampler (each output sample is the average of the input it
/// covers, so downsampling does not alias) plus channel mix-down.
pub struct MicConverter {
    ratio: f64,
    channels: usize,
    sum: f64,
    filled: f64,
    peak: f32,
}

impl MicConverter {
    pub fn new(in_rate: u32, channels: u16) -> Self {
        MicConverter {
            ratio: f64::from(in_rate) / f64::from(OUT_RATE),
            channels: usize::from(channels.max(1)),
            sum: 0.0,
            filled: 0.0,
            peak: 0.0,
        }
    }

    /// Interleaved samples in -1.0..=1.0 → PCM16 bytes appended to `out`.
    pub fn push(&mut self, interleaved: &[f32], out: &mut Vec<u8>) {
        for frame in interleaved.chunks_exact(self.channels) {
            let mono = frame.iter().sum::<f32>() / self.channels as f32;
            self.peak = self.peak.max(mono.abs());
            let mut left = 1.0f64;
            while left > 1e-9 {
                let take = left.min(self.ratio - self.filled);
                self.sum += f64::from(mono) * take;
                self.filled += take;
                left -= take;
                if self.filled >= self.ratio - 1e-9 {
                    let v = (self.sum / self.ratio).clamp(-1.0, 1.0);
                    out.extend_from_slice(&((v * 32767.0).round() as i16).to_le_bytes());
                    self.sum = 0.0;
                    self.filled = 0.0;
                }
            }
        }
    }

    /// The loudest sample since the last call, 0.0..=1.0 (a level meter).
    pub fn take_peak(&mut self) -> f32 {
        std::mem::take(&mut self.peak)
    }
}

pub fn from_i16(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|&s| f32::from(s) / 32768.0).collect()
}

pub fn from_u16(samples: &[u16]) -> Vec<f32> {
    samples.iter().map(|&s| (f32::from(s) - 32768.0) / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(bytes: &[u8]) -> Vec<i16> {
        bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    #[test]
    fn half_the_rate_gives_half_the_samples_with_the_level_kept() {
        let mut c = MicConverter::new(48_000, 1);
        let mut out = Vec::new();
        c.push(&vec![0.5; 4_800], &mut out);
        let s = samples(&out);
        assert_eq!(s.len(), 2_400);
        assert!(s.iter().all(|&v| (v - 16_384).abs() <= 1), "{:?}", &s[..3]);
    }

    #[test]
    fn forty_four_one_stays_in_proportion() {
        let mut c = MicConverter::new(44_100, 1);
        let mut out = Vec::new();
        c.push(&vec![0.25; 44_100], &mut out);
        let n = samples(&out).len() as i64;
        assert!((n - 24_000).abs() <= 1, "{n}");
    }

    #[test]
    fn stereo_is_mixed_down_not_doubled() {
        let mut c = MicConverter::new(24_000, 2);
        let mut out = Vec::new();
        c.push(&[1.0, 0.0, 1.0, 0.0], &mut out);
        assert_eq!(samples(&out), vec![16_384, 16_384]);
    }

    #[test]
    fn chunk_boundaries_do_not_change_the_result() {
        let wave: Vec<f32> = (0..9_999).map(|i| ((i as f32) * 0.01).sin() * 0.7).collect();
        let (mut whole, mut parts) = (Vec::new(), Vec::new());
        MicConverter::new(44_100, 1).push(&wave, &mut whole);
        let mut c = MicConverter::new(44_100, 1);
        for piece in wave.chunks(777) {
            c.push(piece, &mut parts);
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn loud_input_clips_instead_of_wrapping() {
        let mut c = MicConverter::new(24_000, 1);
        let mut out = Vec::new();
        c.push(&[3.0, -3.0], &mut out);
        assert_eq!(samples(&out), vec![32_767, -32_767]);
    }

    #[test]
    fn integer_formats_and_the_peak_meter() {
        assert_eq!(from_i16(&[i16::MIN, 0]), vec![-1.0, 0.0]);
        assert_eq!(from_u16(&[0, 32_768]), vec![-1.0, 0.0]);
        let mut c = MicConverter::new(24_000, 1);
        c.push(&[0.1, -0.6, 0.2], &mut Vec::new());
        assert_eq!(c.take_peak(), 0.6);
        assert_eq!(c.take_peak(), 0.0);
    }
}
