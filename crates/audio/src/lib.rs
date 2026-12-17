//! Where audio comes from and goes to, on macOS and Windows. Everything handed out is 16 kHz mono `f32`.
#[cfg(target_os = "macos")]
pub mod apps;
#[cfg(windows)]
#[path = "windows/apps.rs"]
pub mod apps;
pub mod call;
#[cfg(target_os = "macos")]
pub mod media;
#[cfg(windows)]
#[path = "windows/media.rs"]
pub mod media;
pub mod mic;
#[cfg(target_os = "macos")]
pub mod player;
#[cfg(windows)]
#[path = "windows/player.rs"]
pub mod player;
mod resample;
pub mod tab;

pub use resample::Resampler;

pub const SAMPLE_RATE: usize = 16_000;

/// Receives captured audio, on whichever thread captures it.
pub type Sink = Box<dyn FnMut(Vec<f32>) + Send>;
