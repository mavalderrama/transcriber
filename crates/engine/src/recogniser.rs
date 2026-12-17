//! The speech and voice models, loaded and ready. One inference runs at a time.
use crate::models::{self, Times, VOICE};
use crate::words::words;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use transcribe_cpp::{Backend, Feature, Model, ModelOptions, RunOptions, Session, TimestampKind, TranscriptStyle};
use transcriber_core::fbank::{N_MEL, fbank};
use transcriber_core::speakers::{Print, unit};
use transcriber_core::types::Recognised;
use transcriber_core::{chunker, guard, language};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Device {
    #[default]
    Gpu,
    Cpu,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Options {
    /// `None` to detect it.
    pub language: Option<String>,
    /// Leaves out fillers, repetitions and false starts.
    pub clean: bool,
}

/// Seconds spent in each stage.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stages {
    pub features: f64,
    pub encoder: f64,
    pub decoder: f64,
}

impl Stages {
    pub fn add(&mut self, other: Stages) {
        self.features += other.features;
        self.encoder += other.encoder;
        self.decoder += other.decoder;
    }
}

/// A benchmark's medians, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Benchmark {
    pub clip: f64,
    pub total: f64,
    pub stages: Stages,
}

const BENCH_RUNS: usize = 3;

/// A recognised piece of audio, the language it was in, and the seconds the model took.
pub struct Heard {
    pub result: Recognised,
    pub language: Option<String>,
    pub busy: f64,
    pub stages: Stages,
}

/// What turns sound into words.
pub trait Recognise: Send + Sync {
    /// The longest piece of a recording to transcribe at once, in seconds.
    fn longest(&self) -> usize;

    /// Transcribes up to 35 s of audio.
    fn transcribe(&self, audio: &[f32], options: &Options) -> Result<Heard>;

    /// Times a clip: once to warm up, then the median of three.
    fn benchmark(&self, audio: &[f32]) -> Result<Benchmark> {
        let options = Options { language: Some("en".into()), clean: false };
        let mut runs = vec![];
        for i in 0..=BENCH_RUNS {
            let heard = self.transcribe(audio, &options)?;
            if i > 0 {
                runs.push((heard.busy, heard.stages));
            }
        }
        runs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (total, stages) = runs[BENCH_RUNS / 2];
        Ok(Benchmark { clip: transcriber_core::seconds(audio.len()), total, stages })
    }
}

pub struct Recogniser {
    session: Mutex<Session>,
    pub times: Times,
    kind: TimestampKind,
    languages: Vec<String>,
    detects: bool,
    clean: bool,
}

impl Recogniser {
    /// Loads a model by its id.
    pub fn load(id: &str, device: Device) -> Result<Self> {
        let store = models::store();
        let model = store.find(id).context("that model isn't known any more; choose another")?;
        Self::open(&store.path(&model), device)
    }

    pub fn open(path: &Path, device: Device) -> Result<Self> {
        let backend = match device {
            Device::Gpu if cfg!(target_os = "macos") => Backend::Metal,
            Device::Gpu if cfg!(feature = "vulkan") => Backend::Vulkan,
            // the best there is in this build: the CPU, in one without a GPU backend
            Device::Gpu => Backend::Auto,
            Device::Cpu => Backend::Cpu,
        };
        let options = ModelOptions { backend, ..Default::default() };
        let model = Model::load_with(path, &options).context("couldn't load the speech model")?;
        let caps = model.capabilities()?;
        Ok(Self {
            session: Mutex::new(model.session()?),
            times: models::times_of(caps.max_timestamp_kind),
            kind: caps.max_timestamp_kind,
            languages: caps.languages,
            detects: caps.supports_language_detect,
            clean: model.supports(Feature::TranscriptStyle),
        })
    }

    /// What to tell the model of the language: what was chosen, in its own terms, or something if it must be told.
    fn hint(&self, chosen: Option<&str>) -> Option<String> {
        let known = chosen.and_then(|l| language::for_model(l, &self.languages));
        let fallback = || language::for_model("en", &self.languages).or(self.languages.first().map(String::as_str));
        known.or_else(|| if self.detects || self.languages.len() < 2 { None } else { fallback() }).map(Into::into)
    }

    fn run(
        &self,
        session: &mut Session,
        audio: &[f32],
        language: Option<&str>,
        options: &Options,
        stages: &mut Stages,
    ) -> Result<Recognised> {
        let style = match options.clean {
            _ if !self.clean => TranscriptStyle::Default,
            true => TranscriptStyle::Clean,
            false => TranscriptStyle::Verbatim,
        };
        let options = RunOptions {
            timestamps: self.kind,
            transcript_style: style,
            language: language.map(Into::into),
            ..Default::default()
        };
        use transcribe_cpp::Error::{OutputRepetition, OutputTruncated};
        let (transcript, incomplete) = match session.run(audio, &options) {
            Ok(t) => (t, false),
            // a capped or looping decode still has what it wrote
            Err(OutputTruncated { partial: Some(t), .. } | OutputRepetition { partial: Some(t), .. }) => (*t, true),
            Err(e) => return Err(e.into()),
        };
        stages.features += f64::from(transcript.timings.mel_ms) / 1000.0;
        stages.encoder += f64::from(transcript.timings.encode_ms) / 1000.0;
        stages.decoder += f64::from(transcript.timings.decode_ms) / 1000.0;
        Ok(Recognised { text: transcript.text.trim().into(), words: words(&transcript), incomplete })
    }
}

impl Recognise for Recogniser {
    fn longest(&self) -> usize {
        if self.times == Times::None { chunker::SHORT } else { chunker::LONG }
    }

    fn transcribe(&self, audio: &[f32], options: &Options) -> Result<Heard> {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let start = Instant::now();
        let mut stages = Stages::default();
        let hint = self.hint(options.language.as_deref());
        let mut result =
            guard::guarded(audio, &mut |a| self.run(&mut session, a, hint.as_deref(), options, &mut stages))?;
        let mut lang = hint.as_deref().map(|l| language::base(l).to_owned());
        if lang.is_none() {
            lang = language::detect(&result.text, &self.languages).map(Into::into);
            if let Some(l) = lang.as_deref().filter(|l| self.times == Times::Word && language::needs_hint(l)) {
                let hint = language::for_model(l, &self.languages);
                result = guard::guarded(audio, &mut |a| self.run(&mut session, a, hint, options, &mut stages))?;
            }
        }
        Ok(Heard { result, language: lang, busy: start.elapsed().as_secs_f64(), stages })
    }
}

pub struct VoicePrinter {
    session: Mutex<ort::session::Session>,
    _environment: std::sync::Arc<ort::environment::Environment>,
}

impl VoicePrinter {
    pub fn load() -> Result<Self> {
        let environment = std::sync::Arc::new(ort::init().with_telemetry(false).build()?);
        let session = ort::session::Session::builder(&environment)?
            .commit_from_file(models::store().path(&models::store().find(VOICE).expect("always known")))
            .context("couldn't load the voice model")?;
        Ok(Self { session: Mutex::new(session), _environment: environment })
    }

    pub fn print(&self, audio: &[f32]) -> Result<Print> {
        let features = fbank(audio);
        let input = ort::value::Tensor::from_array(([1, features.len() / N_MEL, N_MEL], features))?;
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let out = session.run(ort::inputs!["feats" => input])?;
        Ok(unit(out["embs"].try_extract_tensor::<f32>()?.1))
    }
}
