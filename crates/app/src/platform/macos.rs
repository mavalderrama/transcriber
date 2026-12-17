//! macOS.
use super::{Keys, LocalTime};
use anyhow::{Result, anyhow};
use gpui_kit::{TitlebarOptions, point, px};
use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSString};
use std::path::Path;

/// Ends the process at once, without running exit handlers.
pub fn exit_now() -> ! {
    // SAFETY: ends the process without running exit handlers, which is the point.
    unsafe { libc::_exit(0) }
}

/// The font families installed, as the system names them.
pub fn font_families() -> Vec<String> {
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontManagerCopyAvailableFontFamilyNames() -> *mut NSArray<NSString>;
    }
    // SAFETY: the call takes nothing and returns an array of strings that is ours to release, or null.
    let names = unsafe { Retained::from_raw(CTFontManagerCopyAvailableFontFamilyNames()) };
    names.iter().flat_map(|n| n.iter()).map(|n| n.to_string()).collect()
}

/// The user's first language, such as `es-CO`.
pub fn preferred_language() -> String {
    let first = objc2_foundation::NSLocale::preferredLanguages().firstObject();
    first.map(|l| l.to_string()).unwrap_or_default()
}

/// The processor time this app has used, in seconds.
pub fn cpu_seconds() -> f64 {
    // SAFETY: an all-zero rusage is valid, and the call only writes to it.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + f64::from(t.tv_usec) / 1e6;
    seconds(usage.ru_utime) + seconds(usage.ru_stime)
}

/// The memory this app takes, as Activity Monitor counts it (the GPU's included: it is the same memory).
pub fn memory() -> u64 {
    // SAFETY: an all-zero rusage_info_v4 is valid, and the call writes one of them, as the flavour says.
    unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let to = (&raw mut info).cast::<libc::rusage_info_t>();
        libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, to);
        info.ri_phys_footprint
    }
}

pub fn local_time(seconds: u64) -> LocalTime {
    let t = seconds as libc::time_t;
    // SAFETY: an all-zero tm is valid; the call reads the time and writes the struct.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    LocalTime {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as usize,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
        offset: tm.tm_gmtoff,
    }
}

/// Puts a file or folder in the Trash, so that it can be had back.
pub fn trash(path: &Path) -> Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| anyhow!("{e}"))
}

/// The browsers that can share a tab's sound, by which is most used.
const ABLE: [&str; 7] = [
    "com.google.Chrome",
    "com.microsoft.edgemac",
    "com.brave.Browser",
    "company.thebrowser.Browser",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "org.chromium.Chromium",
];

/// Opens an address in the first browser there is that can share a tab. Blocks.
pub fn open_in_browser(address: &str) -> bool {
    ABLE.iter().any(|id| {
        let open = std::process::Command::new("/usr/bin/open").args(["-b", id, address]).output();
        open.is_ok_and(|o| o.status.success())
    })
}

/// The window's title bar, drawn by the app, and whether the app moves the window.
pub fn titlebar(title: &str) -> (TitlebarOptions, bool) {
    let bar = TitlebarOptions {
        title: Some(title.to_owned().into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(18.), px(18.))),
    };
    (bar, true)
}

/// Option, held while the app opens: a way out of a skin that can't be used.
pub fn reset_key_is_held() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
    }
    const SESSION: i32 = 0;
    const OPTION: u64 = 1 << 19;
    // SAFETY: only reads which modifier keys are down.
    unsafe { CGEventSourceFlagsState(SESSION) & OPTION != 0 }
}

/// Where the user allows the microphone.
pub const MICROPHONE_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
/// Where the user allows listening to other apps.
pub const AUDIO_SETTINGS: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture";

/// The keys for each action, with the modifiers of this system.
pub const KEYS: Keys = Keys {
    quit: "cmd-q",
    close: "cmd-w",
    settings: "cmd-,",
    new: "cmd-n",
    open: "cmd-o",
    record: "cmd-r",
    find: "cmd-f",
    export: "cmd-e",
    copy_text: "cmd-shift-c",
    sidebar: "alt-cmd-s",
    inspector: "alt-cmd-i",
    full: "ctrl-cmd-f",
};

/// How this system writes what the app's texts say for macOS: the same.
pub fn wording(text: &'static str) -> &'static str {
    text
}
