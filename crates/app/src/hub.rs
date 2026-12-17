//! The models at work: downloading, adding and loading them, for every window.
use crate::i18n::tr;
use crate::settings::{self, Settings};
use gpui_kit::{App, AppContext, AsyncApp, Context, Entity, Global, Task};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use transcriber_engine::models::{HubFile, Model, VOICE, store};
use transcriber_engine::recogniser::{Benchmark, Device, Recogniser, VoicePrinter};
use transcriber_engine::session::Models;

/// Something slow being done with the models.
#[derive(Clone)]
pub struct Job {
    /// The model's id, if it's about one.
    pub model: Option<String>,
    pub name: String,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
}

impl Job {
    fn new(model: Option<&Model>, name: String) -> Self {
        Self {
            model: model.map(|m| m.id.clone()),
            name,
            done: Arc::default(),
            total: Arc::new(AtomicU64::new(model.map_or(0, |m| m.bytes))),
            cancelled: Arc::default(),
        }
    }

    pub fn done(&self) -> u64 {
        self.done.load(Relaxed)
    }

    pub fn total(&self) -> u64 {
        self.total.load(Relaxed)
    }

    pub fn part(&self) -> f32 {
        self.done() as f32 / self.total().max(1) as f32
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }

    /// What the engine calls as it goes.
    fn progress(&self) -> impl FnMut(u64, u64) -> bool + Send + 'static {
        let job = self.clone();
        move |done, total| {
            job.done.store(done, Relaxed);
            job.total.store(total, Relaxed);
            !job.cancelled.load(Relaxed)
        }
    }
}

#[derive(Clone)]
struct Loaded {
    model: String,
    device: Device,
    recogniser: Arc<Recogniser>,
}

type Then = Box<dyn FnOnce(&mut App)>;

#[derive(Default)]
pub struct Hub {
    pub job: Option<Job>,
    /// Downloads waiting for their turn.
    queue: Vec<Model>,
    /// What to do once everything asked for is here.
    then: Option<Then>,
    pub error: Option<String>,
    loaded: Option<Loaded>,
    voice: Option<Arc<VoicePrinter>>,
    pub benchmarking: bool,
    pub benchmarks: Vec<(String, Benchmark)>,
}

struct Shared(Entity<Hub>);
impl Global for Shared {}

pub fn start(cx: &mut App) {
    let hub = cx.new(|_| Hub::default());
    cx.set_global(Shared(hub));
    cx.background_spawn(async { store().scan() }).detach(); // what was put in the folder by hand
}

pub fn hub(cx: &App) -> Entity<Hub> {
    cx.global::<Shared>().0.clone()
}

impl Hub {
    pub fn is_waiting(&self, model: &Model) -> bool {
        self.queue.iter().any(|m| m.id == model.id)
    }

    /// Downloads models one after another, and then does something.
    pub fn download(&mut self, models: Vec<Model>, then: Option<Then>, cx: &mut Context<Self>) {
        let busy = self.job.as_ref().and_then(|j| j.model.clone());
        let known = |q: &[Model], m: &Model| q.iter().any(|x| x.id == m.id) || busy.as_ref() == Some(&m.id);
        for m in models {
            if !known(&self.queue, &m) {
                self.queue.push(m);
            }
        }
        self.then = then.or(self.then.take());
        self.next(cx);
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return cx.notify();
        }
        if self.queue.is_empty() {
            if let Some(then) = self.then.take() {
                cx.defer(then);
            }
            return cx.notify();
        }
        let model = self.queue.remove(0);
        let job = Job::new(Some(&model), model.name.clone());
        let mut progress = job.progress();
        self.run(job, move || store().download(&model, &mut progress), |_, (), _| {}, cx);
    }

    /// Does a job in the background, one at a time, showing how it goes.
    fn run<T: Send + 'static>(
        &mut self,
        job: Job,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let cancelled = job.cancelled.clone();
        self.job = Some(job);
        let work = cx.background_spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.job = None;
                match result {
                    Ok(value) => done(this, value, cx),
                    Err(e) => {
                        this.queue.clear();
                        this.then = None;
                        this.error = (!cancelled.load(Relaxed)).then(|| format!("{e:#}"));
                    }
                }
                this.next(cx);
                cx.refresh_windows();
            });
        })
        .detach();
        // redraws while it goes
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            while let Ok(true) = this.update(cx, |this, cx| {
                cx.notify();
                this.job.is_some()
            }) {
                cx.background_executor().timer(Duration::from_millis(150)).await;
            }
        })
        .detach();
        cx.notify();
    }

    /// Adds a file of the user's, and chooses it.
    pub fn import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let job = Job::new(None, name);
        let mut progress = job.progress();
        self.run(job, move || store().import(&path, &mut progress), Self::choose, cx);
    }

    pub fn add_from_hub(&mut self, file: HubFile, cx: &mut Context<Self>) {
        let job = Job::new(None, file.name().to_owned());
        let mut progress = job.progress();
        self.run(job, move || store().add_from_hub(&file, &mut progress), Self::choose, cx);
    }

    fn choose(&mut self, model: Model, cx: &mut Context<Self>) {
        use_model(&model, cx);
    }

    pub fn change_folder(&mut self, to: Option<PathBuf>, bring: bool, cx: &mut Context<Self>) {
        // files in use would stay open in their old place
        self.unload();
        let job = Job::new(None, tr("Moviendo los modelos", "Moving the models").into());
        let mut progress = job.progress();
        self.run(job, move || store().change_folder(to, bring, &mut progress), |_, (), _| {}, cx);
    }

    fn unload(&mut self) {
        (self.loaded, self.voice) = (None, None);
    }

    pub fn delete(&mut self, model: &Model, cx: &mut Context<Self>) {
        if model.id == VOICE {
            self.voice = None;
        }
        self.loaded.take_if(|l| l.model == model.id);
        self.error = store().delete(model).err().map(|e| format!("{e:#}"));
        cx.notify();
    }

    /// The models that the settings ask for, loading what isn't loaded yet.
    pub fn load(&mut self, cx: &mut Context<Self>) -> Task<anyhow::Result<Models>> {
        let s: Settings = settings::get(cx).clone();
        let model = s.model().id;
        let loaded = self.loaded.take_if(|l| l.model == model && l.device == s.device);
        self.loaded = None; // frees the one no longer wanted before loading another
        self.loaded.clone_from(&loaded);
        let (voice, device) = (self.voice.clone(), s.device);
        let load = cx.background_spawn(async move {
            let loaded = match loaded {
                Some(l) => l,
                None => Loaded { recogniser: Arc::new(Recogniser::load(&model, device)?), model, device },
            };
            let voice = match voice {
                None if s.speakers => Some(Arc::new(VoicePrinter::load()?)),
                v => v,
            };
            anyhow::Ok((loaded, voice))
        });
        cx.spawn(async move |this, cx| {
            let (loaded, voice) = load.await?;
            this.update(cx, |this, _| (this.loaded, this.voice) = (Some(loaded.clone()), voice.clone()))?;
            let voice = voice.filter(|_| s.speakers);
            Ok(Models { recogniser: loaded.recogniser, voice, options: s.options })
        })
    }

    pub fn voice(&self) -> Option<Arc<VoicePrinter>> {
        self.voice.clone()
    }

    pub fn benchmark(&mut self, cx: &mut Context<Self>) {
        self.benchmarking = true;
        let load = self.load(cx);
        let s = settings::get(cx);
        let name = format!("{} · {}", s.model().name, s.device.here().name());
        cx.spawn(async move |this, cx| {
            let result = match load.await {
                Ok(models) => cx.background_spawn(async move { crate::measure::run(&*models.recogniser) }).await,
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.benchmarking = false;
                match result {
                    Ok(b) => this.benchmarks.push((name, b)),
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// Chooses a model, leaving a language it doesn't know or needs to be told settled.
pub fn use_model(model: &Model, cx: &mut App) {
    use transcriber_core::language;
    settings::change(cx, |s| {
        s.model = model.id.clone();
        let known = |l: &str| language::for_model(l, &model.languages).is_some();
        if s.options.language.as_deref().is_some_and(|l| !known(l)) {
            s.options.language = None;
        }
        if s.options.language.is_none() && !model.detects && model.languages.len() > 1 {
            s.options.language = [tr("es", "en"), "en"].into_iter().find(|l| known(l)).map(Into::into);
        }
        s.options.clean &= model.clean;
    });
}
