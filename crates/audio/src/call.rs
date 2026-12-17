//! Calls: what the others say comes out of an app, but what the user says goes straight from the microphone into it.
//! This hears the microphone too, only while that app has it open, and keeps both ends apart but in step.
use crate::{SAMPLE_RATE, apps, mic};
#[cfg(target_os = "macos")]
use cidre::{av, core_audio as ca};
use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

const FRAME: usize = SAMPLE_RATE / 100;
/// The microphone is held back this much, so that what comes out of the speakers is always known before it's heard
/// coming back, however late the app's sound is handed over.
const HELD: usize = FRAME * 16;
/// More than this waiting means that the other end has stopped, or that the two clocks have drifted apart.
const MOST: usize = HELD + FRAME * 15;
const STALLED: Duration = Duration::from_millis(200);
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// What is left when the echo was everything there was: it's silence then, not a whisper to be read.
const NOTHING_LEFT: f32 = 0.003; // of the power: 25 dB

/// Who the user may be talking through.
#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    /// One app, by bundle id or, on Windows, by its program.
    App(String),
    /// Any browser: one tab of it is being heard.
    Browser,
    /// Whatever is calling, when everything is heard.
    Any,
}

impl From<&apps::Target> for Caller {
    fn from(target: &apps::Target) -> Self {
        match target {
            apps::Target::System => Self::Any,
            apps::Target::App(id) => Self::App(id.clone()),
        }
    }
}

impl Caller {
    /// Whether an app is the one the user may be talking through.
    fn may_be(&self, app: &str) -> bool {
        match self {
            Self::App(wanted) => app == wanted,
            Self::Browser => BROWSERS.iter().any(|b| app.starts_with(b)),
            Self::Any => true,
        }
    }
}

/// As macOS knows them, and their programs on Windows.
const BROWSERS: [&str; 18] = [
    "com.google.Chrome",
    "com.microsoft.edgemac",
    "com.brave.Browser",
    "company.thebrowser.Browser",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
    "org.chromium.Chromium",
    "com.apple.Safari",
    "org.mozilla.firefox",
    "com.google.Chrome.canary",
    "chrome.exe",
    "msedge.exe",
    "brave.exe",
    "arc.exe",
    "vivaldi.exe",
    "opera.exe",
    "chromium.exe",
    "firefox.exe",
];

/// Whether a call is under way, as far as the Mac knows: the app has a microphone open. Gives the microphones it uses.
#[cfg(target_os = "macos")]
pub fn under_way(caller: &Caller) -> Option<Vec<String>> {
    let me = std::process::id() as i32;
    let calling = |p: &&ca::Process| {
        let Ok(pid) = p.pid() else { return false };
        pid != me && p.is_running_input().unwrap_or(false) && apps::owner(pid).is_some_and(|(id, _)| caller.may_be(&id))
    };
    let all = ca::System::processes().unwrap_or_default();
    let calling: Vec<&ca::Process> = all.iter().filter(calling).collect();
    let uid = |d: &ca::Device| d.uid().ok().map(|u| u.to_string());
    let used = calling.iter().flat_map(|p| p.devices().unwrap_or_default()).filter_map(|d| uid(&d));
    (!calling.is_empty()).then(|| used.collect())
}

/// Whether a call is under way, as far as Windows knows: the app has a microphone open. Gives the microphones it uses.
#[cfg(windows)]
pub fn under_way(caller: &Caller) -> Option<Vec<String>> {
    among(&apps::microphones_open(), caller)
}

/// The microphones that an app in a call uses, among the ones open, each with its app; `None` if it has none.
#[cfg(any(windows, test))]
fn among(open: &[(String, String)], caller: &Caller) -> Option<Vec<String>> {
    let used: Vec<String> = open.iter().filter(|(app, _)| caller.may_be(app)).map(|(_, mic)| mic.clone()).collect();
    (!used.is_empty()).then_some(used)
}

/// The microphone among those a call uses; the user's own choice if it can't be told.
fn microphone(used: &[String], chosen: Option<String>) -> Option<String> {
    which(&mic::list(), used, chosen)
}

fn which(all: &[mic::Microphone], used: &[String], chosen: Option<String>) -> Option<String> {
    let same = |m: &&mic::Microphone| used.iter().any(|u| m.id.split_once(':').is_some_and(|(_, id)| id == u));
    all.iter().find(same).map(|m| m.id.clone()).or(chosen)
}

/// Whether macOS was told not to let this app hear.
#[cfg(target_os = "macos")]
fn is_denied() -> bool {
    let status = av::CaptureDevice::authorization_status_for_media_type(av::MediaType::audio());
    status.is_ok_and(|s| matches!(s, av::AuthorizationStatus::Denied | av::AuthorizationStatus::Restricted))
}

/// Whether the microphone may not be heard. Windows doesn't ask: if it isn't allowed, it just won't open.
#[cfg(not(target_os = "macos"))]
fn is_denied() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// There's no call: the microphone isn't heard.
    NoCall,
    /// There's one, and the user is left out of it.
    LeftOut,
    Heard,
    /// They should be heard, and can't be.
    Denied,
}

/// The user's voice in a recording: whether they want it there, and how it goes.
pub struct Voice {
    wanted: AtomicBool,
    state: AtomicU8,
}

impl Voice {
    pub fn new(wanted: bool) -> Arc<Self> {
        Arc::new(Self { wanted: AtomicBool::new(wanted), state: AtomicU8::new(State::NoCall as u8) })
    }

    pub fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Relaxed);
    }

    pub fn is_wanted(&self) -> bool {
        self.wanted.load(Relaxed)
    }

    pub fn state(&self) -> State {
        match self.state.load(Relaxed) {
            1 => State::LeftOut,
            2 => State::Heard,
            3 => State::Denied,
            _ => State::NoCall,
        }
    }

    /// Says how it goes; from outside, only to show it.
    pub fn set(&self, state: State) {
        self.state.store(state as u8, Relaxed);
    }
}

/// Both ends of the same stretch of time, as long as each other; the user's is empty when they aren't heard.
pub type Ends = (Vec<f32>, Vec<f32>);

/// Keeps two sources in step, each with its own clock, by how much of each has come.
struct Join {
    theirs: VecDeque<f32>,
    mine: VecDeque<f32>,
    apm: AudioProcessing,
    /// How much the reference is raised: a quiet one isn't taken for a source of echo. Only ever lowered.
    raised: f32,
    last: Instant,
}

impl Join {
    fn new(now: Instant) -> Self {
        let stream = || StreamConfig::new(SAMPLE_RATE as u32, 1);
        let config = Config { echo_canceller: Some(EchoCanceller::default()), ..Default::default() };
        let apm = AudioProcessing::builder().config(config).capture_config(stream()).render_config(stream()).build();
        Self { theirs: VecDeque::new(), mine: vec![0.0; HELD].into(), apm, raised: 8.0, last: now }
    }

    /// Takes what has come from each end, and gives what is ready of both.
    fn push(&mut self, theirs: &[f32], mine: &[f32], now: Instant) -> Ends {
        self.theirs.extend(theirs);
        self.mine.extend(mine);
        if !theirs.is_empty() {
            self.last = now;
        } else if now - self.last > STALLED && self.mine.len() > MOST {
            // the app plays nothing at all: time goes on at the microphone's pace
            let late = self.mine.len() - HELD;
            self.theirs.extend(std::iter::repeat_n(0.0, late.saturating_sub(self.theirs.len())));
        }
        let mut out: Ends = Default::default();
        while self.theirs.len() >= FRAME {
            if self.mine.len() < FRAME {
                // the microphone has nothing to say for this stretch: it has just opened, or its clock is slower
                self.mine.extend(std::iter::repeat_n(0.0, HELD.max(FRAME)));
            }
            let far: Vec<f32> = self.theirs.drain(..FRAME).collect();
            let near: Vec<f32> = self.mine.drain(..FRAME).collect();
            let near = self.without_echo(&far, &near);
            out.0.extend(far);
            out.1.extend(near);
        }
        if !theirs.is_empty() && self.mine.len() > MOST {
            // its clock is faster: a hundredth of a second goes, now and then
            let extra = self.mine.len() - MOST;
            self.mine.drain(..extra.max(FRAME));
        }
        out
    }

    fn without_echo(&mut self, far: &[f32], near: &[f32]) -> Vec<f32> {
        let loudest = far.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        while loudest * self.raised > 0.95 && self.raised > 1.0 {
            self.raised /= 2.0;
        }
        let far: Vec<f32> = far.iter().map(|s| s * self.raised).collect();
        let (mut unused, mut out) = (vec![0.0; FRAME], vec![0.0; FRAME]);
        let done = self.apm.process_render_f32(&[&far], &mut [&mut unused]);
        if done.and_then(|()| self.apm.process_capture_f32(&[near], &mut [&mut out])).is_err() {
            return near.to_vec();
        }
        let power = |a: &[f32]| a.iter().map(|s| s * s).sum::<f32>();
        if power(&out) < NOTHING_LEFT * power(near) {
            out.fill(0.0);
        }
        out
    }
}

/// Passes on what an app plays and, while it's in a call, what the user says. It ends when `theirs` does.
pub fn join(theirs: Receiver<Vec<f32>>, caller: Caller, chosen: Option<String>, voice: Arc<Voice>) -> Receiver<Ends> {
    let call = move || under_way(&caller);
    let open = move |used: &[String], to: Sender<Vec<f32>>| {
        if is_denied() {
            return None;
        }
        let id = microphone(used, chosen.clone());
        let opened = mic::capture(id.as_deref(), Box::new(move |pcm| drop(to.send(pcm))));
        opened.inspect_err(|e| eprintln!("the user's microphone: {e:#}")).ok()
    };
    join_with(theirs, voice, call, open, is_denied)
}

/// The same with any way to tell that there's a call, and to hear the user: `open`'s result is kept while they are.
fn join_with<M: 'static>(
    theirs: Receiver<Vec<f32>>,
    voice: Arc<Voice>,
    call: impl Fn() -> Option<Vec<String>> + Send + 'static,
    open: impl Fn(&[String], Sender<Vec<f32>>) -> Option<M> + Send + 'static,
    denied: impl Fn() -> bool + Send + 'static,
) -> Receiver<Ends> {
    let (to, ends) = channel();
    let run = move || {
        let mut heard: Option<(M, Receiver<Vec<f32>>, Join)> = None;
        let mut looked: Option<Instant> = None;
        // a microphone that won't open isn't tried again until the call is another
        let mut failed = false;
        loop {
            let mut pcm = match theirs.recv_timeout(Duration::from_millis(20)) {
                Ok(pcm) => pcm,
                Err(RecvTimeoutError::Timeout) => vec![],
                Err(RecvTimeoutError::Disconnected) => break,
            };
            pcm.extend(theirs.try_iter().flatten());
            let now = Instant::now();
            // the user's choice counts at once
            let changed = if voice.is_wanted() { voice.state() == State::LeftOut } else { heard.is_some() };
            if looked.is_none_or(|l| now - l >= LOOK_EVERY) || changed {
                looked = Some(now);
                let used = call();
                failed &= used.is_some() && voice.is_wanted();
                // macOS asks as the microphone is opened, and the answer may be no
                failed |= heard.is_some() && denied();
                match used {
                    Some(used) if voice.is_wanted() && !failed => {
                        if heard.is_none() {
                            let (said, mine) = channel();
                            heard = open(&used, said).map(|m| (m, mine, Join::new(now)));
                            failed = heard.is_none();
                        }
                        voice.set(if failed { State::Denied } else { State::Heard });
                    }
                    used => {
                        if let Some((_, mine, mut join)) = heard.take() {
                            let _ = to.send(join.push(&[], &mine.try_iter().flatten().collect::<Vec<_>>(), now));
                        }
                        voice.set(match used {
                            None => State::NoCall,
                            Some(_) if failed => State::Denied,
                            Some(_) => State::LeftOut,
                        });
                    }
                }
            }
            let ends = match &mut heard {
                Some((_, mine, join)) => join.push(&pcm, &mine.try_iter().flatten().collect::<Vec<_>>(), now),
                None => (pcm, vec![]),
            };
            if !ends.0.is_empty() && to.send(ends).is_err() {
                break;
            }
        }
        voice.set(State::NoCall);
    };
    if let Err(e) = std::thread::Builder::new().name("call".into()).spawn(run) {
        eprintln!("call: {e}");
    }
    ends
}

/// Two recordings as the two ends of a call, for trying it without one.
pub fn join_files(theirs: Receiver<Vec<f32>>, mine: Receiver<Vec<f32>>) -> Receiver<Ends> {
    let mine = std::sync::Mutex::new(Some(mine));
    let open = move |_: &[String], to: Sender<Vec<f32>>| {
        let mine = mine.lock().ok()?.take()?;
        std::thread::spawn(move || mine.iter().try_for_each(|pcm| to.send(pcm)));
        Some(())
    };
    join_with(theirs, Voice::new(true), || Some(vec![]), open, || false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_the_app_with_a_microphone_open() {
        let open = [("ms-teams.exe", "{a}"), ("obs64.exe", "{b}"), ("ms-teams.exe", "{c}"), ("msedge.exe", "{b}")]
            .map(|(app, mic)| (app.to_owned(), mic.to_owned()));
        let mics = |caller: Caller| among(&open, &caller).map(|m| m.join(" "));
        assert_eq!(mics(Caller::App("ms-teams.exe".into())).as_deref(), Some("{a} {c}"));
        assert_eq!(mics(Caller::App("slack.exe".into())), None);
        assert_eq!(mics(Caller::Browser).as_deref(), Some("{b}"));
        assert_eq!(mics(Caller::Any).as_deref(), Some("{a} {b} {c} {b}"));
        assert_eq!(among(&[], &Caller::Any), None);
    }

    #[test]
    fn browsers_are_known_on_both_systems() {
        for app in ["com.google.Chrome", "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"] {
            assert!(Caller::Browser.may_be(app), "{app}");
        }
        for app in ["com.tinyspeck.slackmacgap", "ms-teams.exe", "slack.exe", "zoom.exe"] {
            assert!(!Caller::Browser.may_be(app), "{app}");
        }
    }

    fn tone(n: usize, hz: f32, loud: f32) -> Vec<f32> {
        (0..n).map(|i| loud * (i as f32 * hz * std::f32::consts::TAU / SAMPLE_RATE as f32).sin()).collect()
    }

    /// Something like speech: noise that comes and goes.
    fn babble(n: usize, mut seed: u32, loud: f32) -> Vec<f32> {
        let mut last = 0.0;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                last = 0.7 * last + 0.3 * ((seed >> 8) as f32 / 8_388_608.0 - 1.0);
                let beat = (i as f32 / SAMPLE_RATE as f32 * 4.0 * std::f32::consts::PI).sin().max(0.0);
                last * beat * loud
            })
            .collect()
    }

    fn rms(a: &[f32]) -> f32 {
        (a.iter().map(|s| s * s).sum::<f32>() / a.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_call_is_the_recorded_apps_own() {
        let slack = Caller::from(&apps::Target::App("com.tinyspeck.slackmacgap".into()));
        assert!(slack.may_be("com.tinyspeck.slackmacgap"));
        assert!(!slack.may_be("us.zoom.xos") && !slack.may_be("com.tinyspeck.slackmacgap.other"));
        for browser in ["com.google.Chrome", "com.google.Chrome.beta", "com.microsoft.edgemac", "com.brave.Browser"] {
            assert!(Caller::Browser.may_be(browser), "{browser}");
        }
        assert!(!Caller::Browser.may_be("com.tinyspeck.slackmacgap"));
        assert!(Caller::from(&apps::Target::System).may_be("us.zoom.xos"));
    }

    #[test]
    fn the_calls_own_microphone_goes_before_the_one_chosen() {
        let mic = |id: &str| mic::Microphone { id: id.into(), name: id.into() };
        let all = [mic("coreaudio:BuiltIn"), mic("coreaudio:AirPods:input")];
        let chosen = Some("coreaudio:BuiltIn".to_owned());
        let used = |u: &[&str]| which(&all, &u.iter().map(|&u| u.to_owned()).collect::<Vec<_>>(), chosen.clone());
        assert_eq!(used(&["AirPods:input"]).as_deref(), Some("coreaudio:AirPods:input"));
        assert_eq!(used(&["Speakers"]), chosen);
        assert_eq!(used(&[]), chosen);
        assert_eq!(which(&all, &[], None), None);
    }

    #[test]
    fn the_two_ends_stay_in_step_for_an_hour() {
        // a microphone whose clock is a little faster, and one that's slower: as much apart after five minutes as
        // clocks that differ by 50 parts in a million are after an hour
        for drift in [1.0006, 0.9994] {
            let start = Instant::now();
            let mut join = Join::new(start);
            let (mut given, mut out, mut worst) = (0usize, 0usize, 0usize);
            for i in 1..=3000 {
                let due = (i as f64 * 1600.0 * drift) as usize;
                let ends = join.push(&[0.0; 1600], &vec![0.0; due - given], start + Duration::from_millis(100 * i));
                given = due;
                assert_eq!(ends.0.len(), ends.1.len());
                out += ends.0.len();
                worst = worst.max(join.mine.len());
            }
            assert_eq!(out, 300 * SAMPLE_RATE);
            assert!(worst <= MOST + 2 * FRAME, "{worst}");
        }
    }

    #[test]
    fn the_others_coming_back_from_the_speakers_are_taken_out() {
        let n = 20 * SAMPLE_RATE;
        let (far, me) = (babble(n, 7, 0.5), babble(n, 99, 0.3));
        for (late, loud) in [(320, 0.5), (2400, 0.3), (320, 0.0)] {
            let start = Instant::now();
            let mut join = Join::new(start);
            let mut mine = vec![];
            for i in 0..n / FRAME {
                let at = i * FRAME;
                // the first half just them; then the user as well
                let heard = |k: usize| {
                    let echo = if k >= late { far[k - late] * loud } else { 0.0 };
                    echo + if k > n / 2 { me[k] } else { 0.0 }
                };
                let near: Vec<f32> = (at..at + FRAME).map(heard).collect();
                mine.extend(join.push(&far[at..at + FRAME], &near, start + Duration::from_millis(10 * i as u64)).1);
            }
            let echo = rms(&far) * loud;
            let left = rms(&mine[5 * SAMPLE_RATE..9 * SAMPLE_RATE]);
            assert!(left <= echo * 0.1 + 1e-4, "{late} {loud}: {left} of {echo}");
            let me_left = rms(&mine[12 * SAMPLE_RATE..19 * SAMPLE_RATE]);
            assert!(me_left > rms(&me) * 0.4, "{late} {loud}: {me_left} of {}", rms(&me));
        }
    }

    #[test]
    fn the_user_is_heard_only_in_a_call_and_if_they_want() {
        use std::sync::atomic::AtomicUsize;
        let (say, theirs) = channel::<Vec<f32>>();
        let (calling, opened, closed) =
            (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        struct Mic(Arc<AtomicUsize>, Arc<AtomicBool>);
        impl Drop for Mic {
            fn drop(&mut self) {
                self.1.store(true, Relaxed);
                self.0.fetch_add(1, Relaxed);
            }
        }
        let voice = Voice::new(true);
        let no = Arc::new(AtomicBool::new(false));
        let (c, o, d, n) = (calling.clone(), opened.clone(), closed.clone(), no.clone());
        let ends = join_with(
            theirs,
            voice.clone(),
            move || c.load(Relaxed).then(Vec::new),
            move |_, to| {
                o.fetch_add(1, Relaxed);
                let over = Arc::new(AtomicBool::new(false));
                let stop = over.clone();
                std::thread::spawn(move || {
                    while !stop.load(Relaxed) && to.send(tone(160, 440.0, 0.2)).is_ok() {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                });
                Some(Mic(d.clone(), over))
            },
            move || n.load(Relaxed),
        );
        std::thread::spawn(move || {
            while say.send(vec![0.0; 160]).is_ok() {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let listen = |time: u64| {
            let until = Instant::now() + Duration::from_millis(time);
            let mut mine = vec![];
            while Instant::now() < until {
                mine = ends.recv_timeout(Duration::from_secs(1)).unwrap().1;
            }
            rms(&mine)
        };
        // as soon as they are: a busy computer may take its time
        let heard = || {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until {
                if rms(&ends.recv_timeout(Duration::from_secs(5)).unwrap().1) > 0.05 {
                    return true;
                }
            }
            false
        };
        assert_eq!((listen(700), voice.state(), opened.load(Relaxed)), (0.0, State::NoCall, 0));
        calling.store(true, Relaxed); // the call starts late
        assert!(heard());
        assert_eq!((voice.state(), opened.load(Relaxed)), (State::Heard, 1));
        voice.want(false); // and at once, when they don't want to be heard
        listen(100);
        assert_eq!((listen(50), voice.state(), closed.load(Relaxed)), (0.0, State::LeftOut, 1));
        voice.want(true);
        assert!(heard());
        calling.store(false, Relaxed);
        listen(700);
        assert_eq!((listen(50), voice.state(), closed.load(Relaxed)), (0.0, State::NoCall, 2));
        // macOS asks, and the answer is no: it isn't tried again in this call
        calling.store(true, Relaxed);
        assert!(heard());
        no.store(true, Relaxed);
        listen(700);
        assert_eq!((listen(600), voice.state(), opened.load(Relaxed)), (0.0, State::Denied, 3));
    }

    #[test]
    fn time_goes_on_when_only_the_user_speaks() {
        let start = Instant::now();
        let mut join = Join::new(start);
        join.push(&[0.1; 1600], &[0.0; 1600], start);
        let mut out = 0;
        for i in 1..=100 {
            out += join.push(&[], &[0.2; 1600], start + Duration::from_millis(100 * i)).1.len();
        }
        assert!((9 * SAMPLE_RATE..=10 * SAMPLE_RATE).contains(&out), "{out}");
    }
}
