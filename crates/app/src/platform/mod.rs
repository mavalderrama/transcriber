//! What differs between macOS and Windows. Each system's file has the same functions.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// A moment in this computer's time zone.
pub struct LocalTime {
    pub year: i32,
    /// From 0.
    pub month: usize,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    /// Seconds ahead of UTC.
    pub offset: i64,
}

/// The keys for each action, with the modifiers of the system.
pub struct Keys {
    pub quit: &'static str,
    pub close: &'static str,
    pub settings: &'static str,
    pub new: &'static str,
    pub open: &'static str,
    pub record: &'static str,
    pub find: &'static str,
    pub export: &'static str,
    pub copy_text: &'static str,
    pub sidebar: &'static str,
    pub inspector: &'static str,
    pub full: &'static str,
}
