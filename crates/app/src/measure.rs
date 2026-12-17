//! How fast transcription goes on this computer, and what it takes.
use std::time::Instant;
use transcriber_engine::recogniser::{Benchmark, Recognise};

/// 25 s of English, from FLEURS (CC BY 4.0).
const CLIP: &[u8] = include_bytes!("../assets/bench.wav");

use crate::platform::cpu_seconds;
pub use crate::platform::memory;

/// Processor use, sampled about once a second.
pub struct Load {
    at: Instant,
    cpu: f64,
    /// 1.0 is one core.
    pub share: f64,
}

impl Load {
    pub fn new() -> Self {
        Self { at: Instant::now(), cpu: cpu_seconds(), share: 0.0 }
    }

    /// Returns whether there's a new figure.
    pub fn sample(&mut self) -> bool {
        let elapsed = self.at.elapsed().as_secs_f64();
        if elapsed < 1.0 {
            return false;
        }
        let cpu = cpu_seconds();
        self.share = (cpu - self.cpu) / elapsed;
        (self.at, self.cpu) = (Instant::now(), cpu);
        true
    }
}

/// Times the clip with a model.
pub fn run(recogniser: &dyn Recognise) -> anyhow::Result<Benchmark> {
    let clip = hound::WavReader::new(CLIP)?.into_samples::<i16>();
    let clip: Vec<f32> = clip.map(|s| s.map(|s| f32::from(s) / 32768.0)).collect::<Result<_, _>>()?;
    recogniser.benchmark(&clip)
}
