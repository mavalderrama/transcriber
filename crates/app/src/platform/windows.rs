//! Windows.
use super::{Keys, LocalTime};
use anyhow::{Result, bail};
use gpui_kit::TitlebarOptions;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, TerminateProcess};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MB_ICONINFORMATION, MessageBoxW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

/// Ends the process at once, without running exit handlers.
pub fn exit_now() -> ! {
    // SAFETY: ends this process; nothing runs after it.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::abort()
}

/// Takes the library for this app, until what it gives is dropped. `None` if another Transcriber has it, which is then
/// brought to the front.
pub fn take_place() -> Option<Option<std::fs::File>> {
    let mut place = None;
    let claim = || match transcriber_engine::files::claim(&transcriber_engine::files::folder()) {
        Ok(Some(file)) => {
            place = Some(file);
            true
        }
        Ok(None) => false,
        Err(e) => {
            eprintln!("the library's folder: {e:#}");
            true // it can't be told: better to open, which says what is wrong with the folder
        }
    };
    let mut shown = false;
    let show = || {
        shown = show_other();
        shown
    };
    if crate::one::may_open(claim, show, std::time::Duration::from_secs(10)) {
        return Some(place);
    }
    if !shown {
        let text = crate::i18n::tr(
            "Transcriber ya está abierto, pero no responde. Ciérralo en el Administrador de tareas y vuelve a abrirlo.",
            "Transcriber is open already, but it isn't answering. Close it in the Task Manager and open it again.",
        );
        // SAFETY: the texts outlive the call, which waits for the user to close the message.
        unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Transcriber"), MB_ICONINFORMATION) };
    }
    None
}

/// Brings the window of the Transcriber that's open to the front, if it has one yet.
fn show_other() -> bool {
    // SAFETY: plain calls with a window that Windows gives; if it's closed meanwhile, they do nothing.
    unsafe {
        // by GPUI's kind of window too: a browser showing the app's page has the same title
        let Ok(window) = FindWindowW(w!("Zed::Window"), w!("Transcriber")) else { return false };
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
    true
}

/// The font families installed, by their English names.
pub fn font_families() -> Vec<String> {
    let mut names = vec![];
    // SAFETY: DirectWrite calls with buffers of the lengths it gives.
    let _ = unsafe {
        (|| -> windows::core::Result<()> {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            let Some(collection) = collection else { return Ok(()) };
            for i in 0..collection.GetFontFamilyCount() {
                let Ok(family) = collection.GetFontFamily(i) else { continue };
                let Ok(localized) = family.GetFamilyNames() else { continue };
                let (mut index, mut exists) = (0u32, BOOL(0));
                if localized.FindLocaleName(w!("en-us"), &mut index, &mut exists).is_err() || !exists.as_bool() {
                    index = 0;
                }
                let Ok(len) = localized.GetStringLength(index) else { continue };
                let mut name = vec![0u16; len as usize + 1];
                if localized.GetString(index, &mut name).is_ok() {
                    names.push(String::from_utf16_lossy(&name[..len as usize]));
                }
            }
            Ok(())
        })()
    };
    names
}

/// The user's language and region, such as `es-CO`.
pub fn preferred_language() -> String {
    let mut name = [0u16; 85];
    // SAFETY: the buffer holds the longest name there is, LOCALE_NAME_MAX_LENGTH.
    let len = unsafe { GetUserDefaultLocaleName(&mut name) };
    String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize])
}

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// The processor time this app has used, in seconds.
pub fn cpu_seconds() -> f64 {
    let (mut created, mut ended, mut kernel, mut user) = Default::default();
    // SAFETY: the call writes the four times of this process.
    match unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user) } {
        Ok(()) => (ticks(kernel) + ticks(user)) as f64 / 1e7,
        Err(_) => 0.0,
    }
}

/// The memory this app has to itself, as Task Manager counts it.
pub fn memory() -> u64 {
    let mut counters =
        PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    let to = (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
    // SAFETY: the extended struct starts with the plain one, and its size is passed along.
    match unsafe { GetProcessMemoryInfo(GetCurrentProcess(), to, counters.cb) } {
        Ok(()) => counters.PrivateUsage as u64,
        Err(_) => 0,
    }
}

pub fn local_time(seconds: u64) -> LocalTime {
    const FROM_1601: u64 = 11_644_473_600;
    let utc_ticks = (seconds + FROM_1601) * 10_000_000;
    let file = |t: u64| FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut here, mut back) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: each call reads one struct and writes another.
    let converted = unsafe {
        FileTimeToSystemTime(&file(utc_ticks), &mut utc).is_ok()
            && SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).is_ok()
            && SystemTimeToFileTime(&here, &mut back).is_ok()
    };
    if !converted {
        here = utc;
        back = file(utc_ticks);
    }
    LocalTime {
        year: i32::from(here.wYear),
        month: usize::from(here.wMonth.max(1) - 1),
        day: i32::from(here.wDay),
        hour: i32::from(here.wHour),
        minute: i32::from(here.wMinute),
        offset: (ticks(back) as i64 - utc_ticks as i64) / 10_000_000,
    }
}

/// Puts a file or folder in the Recycle Bin, so that it can be had back.
pub fn trash(path: &Path) -> Result<()> {
    // the list of paths ends with an empty one
    let mut from: Vec<u16> = path.as_os_str().encode_wide_lossy();
    from.extend([0, 0]);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` is double-null-terminated and outlives the call.
    let failed = unsafe { SHFileOperationW(&mut operation) };
    if failed != 0 || operation.fAnyOperationsAborted.as_bool() {
        bail!("couldn't move {} to the Recycle Bin (error {failed})", path.display());
    }
    Ok(())
}

trait EncodeWide {
    fn encode_wide_lossy(&self) -> Vec<u16>;
}

impl EncodeWide for std::ffi::OsStr {
    fn encode_wide_lossy(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().collect()
    }
}

/// Where the browsers that can share a tab's sound are installed, by which is most used. Edge comes with Windows.
fn able() -> Vec<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (programs, programs_x86, local) = (folder("ProgramFiles"), folder("ProgramFiles(x86)"), folder("LOCALAPPDATA"));
    let mut found = vec![];
    for (bases, path) in [
        ([&programs, &programs_x86, &local], r"Google\Chrome\Application\chrome.exe"),
        ([&programs_x86, &programs, &local], r"Microsoft\Edge\Application\msedge.exe"),
        ([&programs, &programs_x86, &local], r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ([&local, &programs, &programs_x86], r"Vivaldi\Application\vivaldi.exe"),
        ([&local, &programs, &programs_x86], r"Programs\Opera\opera.exe"),
        ([&local, &programs, &programs_x86], r"Chromium\Application\chrome.exe"),
    ] {
        found.extend(bases.into_iter().flatten().map(|b| b.join(path)).filter(|p| p.is_file()));
    }
    found
}

/// Opens an address in the first browser there is that can share a tab.
pub fn open_in_browser(address: &str) -> bool {
    able().into_iter().any(|browser| std::process::Command::new(browser).arg(address).spawn().is_ok())
}

/// The window's title bar: Windows' own, with its buttons.
pub fn titlebar(title: &str) -> (TitlebarOptions, bool) {
    (
        TitlebarOptions {
            title: Some(title.to_owned().into()),
            appears_transparent: false,
            traffic_light_position: None,
        },
        false,
    )
}

/// Shift, held while the app opens: a way out of a skin that can't be used.
pub fn reset_key_is_held() -> bool {
    // SAFETY: only reads whether a key is down.
    unsafe { GetKeyState(i32::from(VK_SHIFT.0)) < 0 }
}

/// Where the user allows the microphone.
pub const MICROPHONE_SETTINGS: &str = "ms-settings:privacy-microphone";
/// Where the sound of the computer is set up: Windows asks no permission to listen to other apps.
pub const AUDIO_SETTINGS: &str = "ms-settings:sound";

/// The keys for each action, with the modifiers of this system.
pub const KEYS: Keys = Keys {
    quit: "ctrl-q",
    close: "ctrl-w",
    settings: "ctrl-,",
    new: "ctrl-n",
    open: "ctrl-o",
    record: "ctrl-r",
    find: "ctrl-f",
    export: "ctrl-e",
    copy_text: "ctrl-shift-c",
    sidebar: "ctrl-b",
    inspector: "ctrl-shift-i",
    full: "f11",
};

/// What the app's texts say for macOS, as it's said on Windows. The longer ones go first.
const WORDS: [(&str, &str); 21] = [
    ("⌥⌘S", "Ctrl+B"),
    ("⌥⌘I", "Ctrl+Shift+I"),
    ("⇧⌘C", "Ctrl+Shift+C"),
    ("⌃⌘F", "F11"),
    ("⌘,", "Ctrl+,"),
    ("⌘R", "Ctrl+R"),
    ("⌘O", "Ctrl+O"),
    ("⌘N", "Ctrl+N"),
    ("⌘E", "Ctrl+E"),
    ("⌘F", "Ctrl+F"),
    ("con ⌥", "con Mayús"),
    ("with ⌥", "with Shift"),
    ("en el Finder", "en el Explorador de archivos"),
    ("in Finder", "in File Explorer"),
    ("en esta Mac", "en este equipo"),
    ("de esta Mac", "de este equipo"),
    ("esta Mac", "este equipo"),
    ("this Mac", "this PC"),
    ("Ajustes del Sistema", "Configuración de Windows"),
    ("System Settings", "Windows Settings"),
    ("macOS", "Windows"),
];

/// How this system writes one of the app's texts. Each is worked out once.
pub fn wording(text: &'static str) -> &'static str {
    static SAID: LazyLock<Mutex<HashMap<&'static str, &'static str>>> = LazyLock::new(Default::default);
    if !WORDS.iter().any(|(mac, _)| text.contains(mac)) {
        return text;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    said.entry(text).or_insert_with(|| {
        let changed = WORDS.iter().fold(text.to_owned(), |t, (mac, windows)| t.replace(mac, windows));
        Box::leak(changed.into_boxed_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_say_what_windows_calls_things() {
        assert_eq!(wording("Mostrar en el Finder"), "Mostrar en el Explorador de archivos");
        assert_eq!(wording("Settings  ⌘,"), "Settings  Ctrl+,");
        assert_eq!(wording("Just the text, full screen  ⌃⌘F"), "Just the text, full screen  F11");
        assert_eq!(wording("Everything is transcribed on this Mac."), "Everything is transcribed on this PC.");
        let same = "Machine translation";
        assert!(std::ptr::eq(wording(same), same));
        assert!(std::ptr::eq(wording("Show in Finder"), wording("Show in Finder")), "worked out once");
    }

    #[test]
    fn times_are_local_and_whole() {
        let t = local_time(1_700_000_000); // 14 November 2023, 22:13 UTC
        assert_eq!(t.offset % 60, 0);
        assert!(t.offset.abs() <= 14 * 3600);
        let minutes = (22 * 60 + 13 + t.offset / 60).rem_euclid(24 * 60);
        assert_eq!(i64::from(t.hour * 60 + t.minute), minutes);
        assert!((2023..=2023).contains(&t.year) && t.month == 10);
        assert!(!preferred_language().is_empty());
        assert!(font_families().iter().any(|f| f == "Segoe UI"));
        assert!(cpu_seconds() >= 0.0 && memory() > 0);
    }
}
