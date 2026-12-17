//! What other apps play, through WASAPI process loopback (Windows 10 version 2004 or later). They go on being heard as
//! usual. An app is known by its program's file name, such as `ms-teams.exe`, and includes the processes it starts.
//!
//! Windows doesn't hand over every app's sound that way: Teams' calls come as faint noise. When an app plays, as Windows
//! meters it, and nothing comes, what the output it plays on sounds like is heard instead, other apps' sound included.
use crate::{Resampler, Sink};
use anyhow::{Context, Result, anyhow};
use std::collections::{BTreeMap, HashMap};
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, AudioSessionStateActive, DEVICE_STATE_ACTIVE,
    EDataFlow, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, IAudioSessionControl2,
    IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM,
    WAVEFORMATEX, eCapture, eRender,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, HSTRING, IUnknown, Interface, PWSTR, Ref, implement};

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// The program's file name, in lower case: `ms-teams.exe`.
    pub bundle_id: String,
    pub name: String,
    /// Playing something now.
    pub playing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Everything but this app.
    System,
    /// One app, by its program's file name, with all the processes it starts.
    App(String),
}

/// Processes that play on behalf of the one that started them, under a name of their own.
const HELPERS: [&str; 1] = ["msedgewebview2.exe"];

/// Has COM on this thread for as long as it lives.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: undone in `drop`, on the same thread, only if it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful `CoInitializeEx` of `init`.
            unsafe { CoUninitialize() }
        }
    }
}

struct Process {
    parent: u32,
    /// The program's file name, in lower case.
    exe: String,
}

/// Every process there is now.
fn processes() -> HashMap<u32, Process> {
    let mut all = HashMap::new();
    // SAFETY: the snapshot is closed before returning, and the entry's size is set as the calls require.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let exe = String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())]);
            all.insert(entry.th32ProcessID, Process { parent: entry.th32ParentProcessID, exe: exe.to_lowercase() });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// The process of the app that a process works for: Chrome for its audio service, Teams for its web views.
fn owner(pid: u32, all: &HashMap<u32, Process>) -> Option<u32> {
    let mut at = pid;
    for _ in 0..32 {
        let me = all.get(&at)?;
        let Some(parent) = all.get(&me.parent).filter(|_| me.parent != at && me.parent != 0) else { break };
        if parent.exe != me.exe && !HELPERS.contains(&me.exe.as_str()) {
            break;
        }
        at = me.parent;
    }
    Some(at)
}

/// A process using a device, to play or to hear.
struct Session {
    pid: u32,
    /// Sound is going through it now; one that isn't is only kept open.
    active: bool,
    device: String,
    /// How loud it is now, as Windows meters it: from 0 to 1.
    peak: f32,
}

/// The audio sessions open on the outputs, or on the microphones.
fn sessions(flow: EDataFlow) -> Result<Vec<Session>> {
    let mut out = vec![];
    // SAFETY: plain COM calls on a thread that has COM.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let Ok(device) = devices.Item(i) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let name = device.GetId().map_or_else(
                |_| String::new(),
                |id| {
                    let name = id.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(id.as_ptr().cast_const().cast()));
                    name
                },
            );
            let Ok(list) = manager.GetSessionEnumerator() else { continue };
            for j in 0..list.GetCount().unwrap_or(0) {
                let Ok(session) = list.GetSession(j).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                let pid = session.GetProcessId().unwrap_or(0);
                if pid != 0 {
                    let active = session.GetState().is_ok_and(|s| s == AudioSessionStateActive);
                    let peak = session.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0);
                    out.push(Session { pid, active, device: name.clone(), peak });
                }
            }
        }
    }
    Ok(out)
}

/// The text of a null-terminated UTF-16 string that the system handed out.
///
/// # Safety
/// `text` points to at least `len` readable `u16`s.
unsafe fn utf16(text: *const u16, len: usize) -> String {
    // SAFETY: as the caller promises.
    let text = unsafe { std::slice::from_raw_parts(text, len) };
    String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())])
}

/// The name a program gives itself, such as "Microsoft Teams", from its file's version information.
fn description(path: &HSTRING) -> Option<String> {
    // SAFETY: the buffer is as large as the system says, and what `VerQueryValueW` points to lies inside it.
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
        let translations =
            VerQueryValueW(data.as_ptr().cast(), &HSTRING::from("\\VarFileInfo\\Translation"), &mut at, &mut len);
        let mut languages = vec![(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0000, 0x04b0)];
        if translations.as_bool() && len >= 4 {
            let first = at as *const u16;
            languages.insert(0, (*first, *first.add(1)));
        }
        languages.into_iter().find_map(|(language, page)| {
            let key = HSTRING::from(format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"));
            let found = VerQueryValueW(data.as_ptr().cast(), &key, &mut at, &mut len).as_bool() && len > 1;
            let text = found.then(|| utf16(at as *const u16, len as usize))?;
            Some(text.trim().to_owned()).filter(|t| !t.is_empty())
        })
    }
}

/// What a running program is called: its own name for itself, or its file's.
fn name_of(pid: u32, exe: &str) -> String {
    // SAFETY: the handle is closed before returning, and the buffer's length is passed along with it.
    let path = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().and_then(|process| {
            let mut buffer = [0u16; 1024];
            let mut len = buffer.len() as u32;
            let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
            let _ = CloseHandle(process);
            read.ok().map(|_| HSTRING::from_wide(&buffer[..len as usize]))
        })
    };
    path.and_then(|p| description(&p)).unwrap_or_else(|| {
        let stem = exe.strip_suffix(".exe").unwrap_or(exe);
        let mut letters = stem.chars();
        letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
    })
}

/// Apps that can be listened to: the ones with an audio session open, those playing first.
pub fn list() -> Vec<App> {
    std::thread::spawn(|| {
        let _com = Com::init();
        let all = processes();
        let me = std::process::id();
        let mut apps: BTreeMap<String, App> = BTreeMap::new();
        for session in sessions(eRender).unwrap_or_default() {
            let Some(root) = owner(session.pid, &all).filter(|&r| r != me) else { continue };
            let exe = all[&root].exe.clone();
            let app = apps.entry(exe.clone()).or_insert_with(|| App {
                bundle_id: exe.clone(),
                name: name_of(root, &exe),
                playing: false,
            });
            app.playing |= session.active;
        }
        let mut apps: Vec<App> = apps.into_values().collect();
        apps.sort_by_key(|a| (!a.playing, a.name.to_lowercase()));
        apps
    })
    .join()
    .unwrap_or_default()
}

/// The apps hearing a microphone now, other than this one, each with the microphone.
pub(crate) fn microphones_open() -> Vec<(String, String)> {
    let _com = Com::init();
    hearing(&sessions(eCapture).unwrap_or_default(), &processes(), std::process::id())
}

fn hearing(sessions: &[Session], all: &HashMap<u32, Process>, me: u32) -> Vec<(String, String)> {
    let active = sessions.iter().filter(|s| s.active);
    let owned = active.filter_map(|s| Some((owner(s.pid, all).filter(|&r| r != me)?, &s.device)));
    owned.map(|(root, device)| (all[&root].exe.clone(), device.clone())).collect()
}

/// The output an app plays loudest on now, and how loud, as Windows meters it; for the whole system, any app but this.
fn playing_on(sessions: &[Session], all: &HashMap<u32, Process>, target: &Target, me: u32) -> Option<(String, f32)> {
    let wanted = |s: &&Session| {
        let Some(root) = owner(s.pid, all) else { return false };
        match target {
            Target::App(id) => all[&root].exe == *id,
            Target::System => root != me,
        }
    };
    let loudest = sessions.iter().filter(|s| s.active).filter(wanted).max_by(|a, b| a.peak.total_cmp(&b.peak));
    loudest.map(|s| (s.device.clone(), s.peak))
}

/// Louder than this, an app is playing something: -40 dB.
const LOUD: f32 = 0.01;
/// Looks, a second apart, at an app playing with nothing heard, after which the capture is taken as deaf to it.
const DEAF_AFTER: u32 = 2;

/// Tells a capture that hears nothing of what the app plays from one that hears its silences.
#[derive(Default)]
struct Deafness {
    unheard: u32,
}

impl Deafness {
    /// Once a second: whether the app is playing, as Windows meters it, and whether anything was heard since the last
    /// look. Says whether the capture is deaf to it.
    fn deaf(&mut self, playing: bool, heard: bool) -> bool {
        if heard {
            self.unheard = 0;
        } else if playing {
            self.unheard += 1;
        }
        self.unheard >= DEAF_AFTER
    }
}

/// The process to listen to (or, for the whole system, to leave out); `None` while the app isn't running.
fn process_of(target: &Target) -> Option<u32> {
    let Target::App(id) = target else { return Some(std::process::id()) };
    let all = processes();
    let mut roots: Vec<u32> =
        all.iter().filter(|(pid, p)| p.exe == *id && owner(**pid, &all) == Some(**pid)).map(|(pid, _)| *pid).collect();
    roots.sort_unstable();
    if roots.len() > 1 {
        // the one playing, if one is
        let sessions = sessions(eRender).unwrap_or_default();
        let playing: Vec<u32> = sessions.iter().filter(|s| s.active).filter_map(|s| owner(s.pid, &all)).collect();
        roots.sort_by_key(|r| !playing.contains(r));
    }
    roots.first().copied()
}

/// Captures until dropped.
pub struct AppCapture {
    stop: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for AppCapture {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Listens to an app or to the whole system. It follows the app as it closes and opens again, and the output it plays
/// on if Windows won't hand over its own sound.
pub fn capture(target: Target, mut sink: Sink) -> Result<AppCapture> {
    let (stop, stopped) = channel::<()>();
    let (ready, started) = channel();
    let thread = std::thread::Builder::new().name("app-audio".into()).spawn(move || {
        let _com = Com::init();
        let mut ready = Some(ready);
        let mut process = process_of(&target);
        // what's heard instead of the app's own sound, once it's been found not to come
        let mut output: Option<String> = None;
        loop {
            let opened = process.map(|p| match &output {
                Some(device) => Loopback::endpoint(device),
                None => Loopback::start(p, &target),
            });
            let mut listening = match opened {
                None => None, // the app isn't running yet
                Some(Ok(l)) => Some(l),
                Some(Err(e)) => match ready.take() {
                    Some(r) => return drop(r.send(Err(e))),
                    None => {
                        eprintln!("app audio: {e:#}");
                        output = None; // the app's own sound, then, the next time
                        None
                    }
                },
            };
            if let Some(r) = ready.take() {
                let _ = r.send(Ok(()));
            }
            let mut deafness = Deafness::default();
            let mut checked = Instant::now();
            loop {
                if !matches!(stopped.try_recv(), Err(TryRecvError::Empty)) {
                    return;
                }
                match listening.as_mut() {
                    Some(l) => {
                        if let Err(e) = l.read(&mut sink) {
                            eprintln!("app audio: {e:#}");
                            listening = None;
                        }
                    }
                    None => std::thread::sleep(Duration::from_millis(250)),
                }
                if checked.elapsed() < Duration::from_secs(1) {
                    continue;
                }
                checked = Instant::now();
                let now = process_of(&target);
                if now != process || (listening.is_none() && now.is_some()) {
                    process = now;
                    break;
                }
                let Some(l) = listening.as_mut() else { continue };
                let sessions = sessions(eRender).unwrap_or_default();
                let loudest = playing_on(&sessions, &processes(), &target, std::process::id());
                let loudest = loudest.filter(|(_, peak)| *peak > LOUD);
                // the app's own sound, or the output it played on: it plays on another now
                let elsewhere = match &output {
                    None => loudest.is_some(),
                    Some(device) => loudest.as_ref().is_some_and(|(d, _)| d != device),
                };
                if deafness.deaf(elsewhere, l.take_heard())
                    && let Some((device, _)) = loudest
                {
                    eprintln!("app audio: nothing comes of what it plays; hearing its output instead: {device}");
                    output = Some(device);
                    break;
                }
            }
        }
    })?;
    started.recv().context("audio thread ended")??;
    Ok(AppCapture { stop: Some(stop), thread: Some(thread) })
}

/// Tells when Windows has opened the loopback. Objects made with `implement` are agile, as Windows asks of it.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Opened(Mutex<Option<Sender<()>>>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Opened_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        if let Some(done) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = done.send(());
        }
        Ok(())
    }
}

/// The format asked of Windows, which converts to it.
const RATE: u32 = 48_000;
const CHANNELS: usize = 2;

/// What to ask Windows for: one process tree's sound, or everything else's.
fn loopback(process: u32, target: &Target) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    let mode = match target {
        Target::System => PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
        Target::App(_) => PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    };
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: mode,
            },
        },
    }
}

/// The parameters as Windows takes them: a blob that points at them. It owns nothing, so it's never let go:
/// dropping a `PROPVARIANT` clears it, which would hand `params`, on the stack, to `CoTaskMemFree`.
fn activation(params: &mut AUDIOCLIENT_ACTIVATION_PARAMS) -> ManuallyDrop<PROPVARIANT> {
    let blob = BLOB {
        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        pBlobData: (params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
    };
    ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob },
                ..Default::default()
            }),
        },
    })
}

/// The format asked of Windows: 16-bit stereo at 48 kHz, which it converts to.
fn pcm_format() -> WAVEFORMATEX {
    let block = (CHANNELS * 2) as u16;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

/// Stereo as mono, and whether there was any sound in it at all: Windows may hand over noise as if it were sound.
fn downmix(pcm: &[i16]) -> (Vec<f32>, bool) {
    let scale = 1.0 / (CHANNELS as f32 * 32_768.0);
    let frames = pcm.as_chunks::<CHANNELS>().0;
    let mono = frames.iter().map(|f| f.iter().map(|&s| f32::from(s)).sum::<f32>() * scale).collect();
    (mono, pcm.iter().any(|&s| s.unsigned_abs() > HUSH))
}

/// Up to this, a sample is noise, not sound: -66 dB. Teams' calls come through process loopback as ±1, not as zeros.
const HUSH: u16 = 16;

/// One process tree's sound, the system's without one, or all that one output plays.
struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
    resampler: Resampler,
    since: Instant,
    /// Frames handed on so far, silence included.
    frames: u64,
    /// Some sound came since it was last asked.
    heard: bool,
}

impl Loopback {
    fn start(process: u32, target: &Target) -> Result<Self> {
        let mut params = loopback(process, target);
        let property = activation(&mut params);
        let (done, opened) = channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Opened(Mutex::new(Some(done))).into();
        // SAFETY: `params` and `property`, which points at it, outlive the call, which copies them; the rest are COM
        // calls on a thread that has COM, with buffers of the sizes they're given.
        unsafe {
            let operation = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&raw const *property),
                &handler,
            )
            .context("Windows can't listen to other apps; it needs Windows 10 version 2004 or later")?;
            opened.recv_timeout(Duration::from_secs(10)).context("Windows didn't open the app's sound")?;
            let mut result = HRESULT(0);
            let mut unknown: Option<IUnknown> = None;
            operation.GetActivateResult(&mut result, &mut unknown)?;
            result.ok().context("opening the app's sound")?;
            let client: IAudioClient = unknown.context("opening the app's sound")?.cast()?;
            Self::running(client)
        }
    }

    /// All that one output plays, by its device id: classic WASAPI loopback.
    fn endpoint(device: &str) -> Result<Self> {
        // SAFETY: plain COM calls on a thread that has COM.
        let client = unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = all.GetDevice(&HSTRING::from(device)).context("the output it played on has gone")?;
            device.Activate::<IAudioClient>(CLSCTX_ALL, None).context("opening the output")?
        };
        Self::running(client)
    }

    /// Starts capturing with a client that has just been opened.
    fn running(client: IAudioClient) -> Result<Self> {
        let format = pcm_format();
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: COM calls on a thread that has COM; `format` outlives `Initialize`, which copies it, and the event is
        // closed if the capture doesn't start.
        unsafe {
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None)
                .map_err(|e| anyhow!("starting the capture: {e}"))?;
            let event = CreateEventW(None, false, false, None)?;
            let started = (|| -> windows::core::Result<IAudioCaptureClient> {
                client.SetEventHandle(event)?;
                let capture: IAudioCaptureClient = client.GetService()?;
                client.Start()?;
                Ok(capture)
            })();
            match started {
                Ok(capture) => Ok(Self {
                    client,
                    capture,
                    event,
                    resampler: Resampler::new(f64::from(RATE)),
                    since: Instant::now(),
                    frames: 0,
                    heard: false,
                }),
                Err(e) => {
                    let _ = CloseHandle(event);
                    Err(anyhow!("starting the capture: {e}"))
                }
            }
        }
    }

    /// Whether any sound came since the last time it was asked.
    fn take_heard(&mut self) -> bool {
        std::mem::take(&mut self.heard)
    }

    /// Waits a little for sound and hands on what there is. Windows sends nothing while the app is quiet, so the
    /// silence is filled in to keep the recording's times true.
    fn read(&mut self, sink: &mut Sink) -> Result<()> {
        let mut mono = vec![];
        // SAFETY: each buffer is read within its GetBuffer/ReleaseBuffer pair, as long as Windows says it is.
        unsafe {
            WaitForSingleObject(self.event, 100);
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    mono.resize(mono.len() + frames as usize, 0.0);
                } else {
                    let pcm = std::slice::from_raw_parts(data as *const i16, frames as usize * CHANNELS);
                    let (more, sound) = downmix(pcm);
                    mono.extend(more);
                    self.heard |= sound;
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        let due = (self.since.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
        let behind = due.saturating_sub(self.frames + mono.len() as u64);
        if mono.is_empty() && behind > u64::from(RATE) / 5 {
            mono.resize(behind as usize, 0.0);
        }
        self.frames += mono.len() as u64;
        if !mono.is_empty() {
            sink(self.resampler.push(&mono));
        }
        Ok(())
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: the client was started by `start`, and the event is ours.
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(list: &[(u32, u32, &str)]) -> HashMap<u32, Process> {
        list.iter().map(|&(pid, parent, exe)| (pid, Process { parent, exe: exe.into() })).collect()
    }

    #[test]
    fn helpers_count_as_the_app_that_starts_them() {
        let all = tree(&[
            (4, 0, "explorer.exe"),
            (10, 4, "ms-teams.exe"),
            (11, 10, "msedgewebview2.exe"),
            (12, 11, "msedgewebview2.exe"),
            (20, 4, "chrome.exe"),
            (21, 20, "chrome.exe"),
            (30, 4, "cmd.exe"),
            (31, 30, "spotify.exe"),
            (40, 999, "orphan.exe"),
        ]);
        assert_eq!(owner(12, &all), Some(10));
        assert_eq!(owner(11, &all), Some(10));
        assert_eq!(owner(21, &all), Some(20));
        assert_eq!(owner(31, &all), Some(31), "an app started from another is its own");
        assert_eq!(owner(40, &all), Some(40));
        assert_eq!(owner(77, &all), None);
    }

    #[test]
    fn where_an_app_sounds_is_the_output_it_plays_loudest_on() {
        let all = tree(&[
            (4, 0, "explorer.exe"),
            (10, 4, "ms-teams.exe"),
            (11, 10, "ms-teams.exe"), // its call engine, which is what plays
            (20, 4, "spotify.exe"),
            (30, 4, "transcriber.exe"),
        ]);
        let session = |pid, active, device: &str, peak| Session { pid, active, device: device.into(), peak };
        let teams = Target::App("ms-teams.exe".into());
        let sessions = [
            session(10, true, "{ring}", 0.1),
            session(11, true, "{speakers}", 0.4),
            session(11, false, "{headset}", 0.9), // kept open, not playing
            session(20, true, "{headset}", 0.6),
            session(30, true, "{speakers}", 0.8), // this app
        ];
        assert_eq!(playing_on(&sessions, &all, &teams, 30), Some(("{speakers}".into(), 0.4)));
        assert_eq!(playing_on(&sessions, &all, &Target::System, 30), Some(("{headset}".into(), 0.6)));
        assert_eq!(playing_on(&sessions, &all, &Target::App("zoom.exe".into()), 30), None);
        assert_eq!(playing_on(&sessions[2..3], &all, &teams, 30), None);
    }

    #[test]
    fn a_capture_is_deaf_when_the_app_plays_and_nothing_comes() {
        let mut d = Deafness::default();
        // quiet, or heard as it plays: it works
        assert!(!d.deaf(false, false));
        assert!(!d.deaf(true, true));
        assert!(!d.deaf(false, false));
        // one look at it playing isn't enough: what it played may come a little later
        assert!(!d.deaf(true, false));
        assert!(d.deaf(true, false));
        // pauses don't count either way
        let mut d = Deafness::default();
        assert!(!d.deaf(true, false));
        assert!(!d.deaf(false, false));
        assert!(d.deaf(true, false));
        // anything heard starts over
        let mut d = Deafness::default();
        assert!(!d.deaf(true, false));
        assert!(!d.deaf(true, true));
        assert!(!d.deaf(true, false));
    }

    #[test]
    fn zeros_are_not_sound() {
        let (mono, heard) = downmix(&[0, 0, 0, 0]);
        assert_eq!((mono, heard), (vec![0.0, 0.0], false));
        // the ±1 that Teams' calls come as, and anything as faint, isn't either
        let (_, heard) = downmix(&[1, -1, 0, 1, -16, 16]);
        assert!(!heard);
        // a sample cancelled by the other channel is still sound
        let (mono, heard) = downmix(&[0, 0, 200, -200, 16_384, 16_384]);
        assert_eq!((mono, heard), (vec![0.0, 0.0, 0.5], true));
    }

    #[test]
    fn what_is_asked_of_windows_is_16_bit_stereo_at_48_khz() {
        let f = pcm_format();
        assert_eq!(
            (f.wFormatTag, f.nChannels, f.nSamplesPerSec, f.wBitsPerSample),
            (WAVE_FORMAT_PCM as u16, 2, 48_000, 16)
        );
        assert_eq!((f.nBlockAlign, f.nAvgBytesPerSec, f.cbSize), (4, 192_000, 0));
    }

    #[test]
    fn the_apps_that_hear_are_told_with_their_microphones() {
        let all = tree(&[
            (4, 0, "explorer.exe"),
            (10, 4, "ms-teams.exe"),
            (11, 10, "msedgewebview2.exe"),
            (20, 4, "chrome.exe"),
            (21, 20, "chrome.exe"),
            (30, 4, "transcriber.exe"),
        ]);
        let session = |pid, active, device: &str| Session { pid, active, device: device.into(), peak: 0.0 };
        let sessions = [
            session(11, true, "{a}"),  // Teams, through its web view
            session(21, false, "{a}"), // it isn't hearing, only could
            session(30, true, "{b}"),  // this app, which isn't a call
            session(99, true, "{b}"),  // it has ended meanwhile
        ];
        assert_eq!(hearing(&sessions, &all, 30), [("ms-teams.exe".to_owned(), "{a}".to_owned())]);
    }

    #[test]
    fn the_activation_points_at_its_parameters_and_frees_nothing() {
        let mut params = loopback(1234, &Target::App("ms-teams.exe".into()));
        for _ in 0..3 {
            let property = activation(&mut params);
            // SAFETY: made just above as a blob.
            let blob = unsafe { property.Anonymous.Anonymous.Anonymous.blob };
            assert_eq!(property_type(&property), VT_BLOB);
            assert_eq!(blob.pBlobData, (&raw mut params).cast());
            assert_eq!(blob.cbSize as usize, size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>());
        } // each goes here: freeing the blob, which is on the stack, would bring the process down
        // SAFETY: made by `loopback` as process loopback parameters.
        let process = unsafe { params.Anonymous.ProcessLoopbackParams };
        assert_eq!(process.TargetProcessId, 1234);
        assert_eq!(process.ProcessLoopbackMode, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE);
        let system = loopback(7, &Target::System);
        // SAFETY: as above.
        assert_eq!(
            unsafe { system.Anonymous.ProcessLoopbackParams }.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
        );
    }

    fn property_type(property: &PROPVARIANT) -> windows::Win32::System::Variant::VARENUM {
        // SAFETY: every PROPVARIANT starts with its type.
        unsafe { property.Anonymous.Anonymous.vt }
    }

    #[test]
    fn apps_are_listed_and_this_one_is_not() {
        let apps = list();
        assert!(apps.iter().all(|a| a.bundle_id.ends_with(".exe") && !a.name.is_empty()), "{apps:?}");
    }
}
