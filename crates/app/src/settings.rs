//! What the user has chosen, kept in a file and shared by every window.
use crate::i18n::tr;
use gpui_kit::{App, Global};
use serde::{Deserialize, Deserializer, Serialize};
use transcriber_audio::apps::Target;
use transcriber_engine::files;
use transcriber_engine::models::{self, Model, store};
use transcriber_engine::recogniser::{Device, Options};
use transcriber_engine::session::Names;

const FILE: &str = "settings.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Microphone,
    App,
    Tab,
    Media,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    Script,
    Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The first use has been gone through.
    pub welcomed: bool,
    pub appearance: Appearance,
    /// The themes for the light and the dark appearance, by name, instead of the skin's or the app's.
    pub light_theme: Option<String>,
    pub dark_theme: Option<String>,
    /// The skin's id.
    pub skin: Option<String>,
    pub sidebar: bool,
    pub inspector: bool,
    pub source: Source,
    pub microphone: Option<String>,
    /// Bundle id and name; `None` for the whole system.
    pub app: Option<(String, String)>,
    /// Transcribe a file as it plays, rather than as fast as possible.
    pub play_along: bool,
    pub options: Options,
    pub speakers: bool,
    /// In a call, the user's microphone is heard too.
    pub my_voice: bool,
    /// What the user is called in transcripts; empty for "me".
    pub my_name: String,
    /// Recordings are named after what was said, once they end.
    pub name_them: bool,
    /// The folders, by id, whose transcripts aren't listed.
    pub folded: Vec<String>,
    #[serde(deserialize_with = "model_id")]
    pub model: String,
    pub device: Device,
    pub speed: f32,
    pub view: View,
    pub waveform: bool,
    /// In the timeline: squeeze words on one lane.
    pub one_lane: bool,
    /// 0 for as many as fit.
    pub columns: u8,
    /// Of the transcript's type, in pixels.
    pub text_size: f32,
    pub skip_pauses: bool,
    pub translate_to: Option<String>,
    /// What the Chrome extension has to know to send a tab; made when tabs are first used.
    pub tab_code: Option<String>,
    /// Programs on this Mac may use the app, with a key.
    pub api: bool,
}

/// Earlier versions had other names for the models.
fn model_id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(models::current_id(&String::deserialize(d)?))
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            welcomed: false,
            appearance: Appearance::System,
            light_theme: None,
            dark_theme: None,
            skin: None,
            sidebar: true,
            inspector: false,
            source: Source::Microphone,
            microphone: None,
            app: None,
            play_along: false,
            options: Options::default(),
            speakers: true,
            my_voice: true,
            my_name: String::new(),
            name_them: true,
            folded: vec![],
            model: models::DEFAULT.into(),
            device: Device::Gpu,
            speed: 1.0,
            view: View::Script,
            waveform: false,
            one_lane: false,
            columns: 1,
            text_size: 16.0,
            skip_pauses: false,
            translate_to: None,
            tab_code: None,
            api: false,
        }
    }
}

impl Global for Settings {}

impl Settings {
    pub fn load() -> Self {
        files::load::<Option<Self>>(FILE).unwrap_or_default()
    }

    pub fn target(&self) -> Target {
        self.app.as_ref().map_or(Target::System, |(id, _)| Target::App(id.clone()))
    }

    /// How the two ends of a call are named.
    pub fn names(&self) -> Names {
        let user = if self.my_name.trim().is_empty() { tr("Yo", "Me") } else { self.my_name.trim() };
        Names { user: user.into(), others: tr("Los demás", "The others").into() }
    }

    /// The speech model chosen, or the usual one if it's gone.
    pub fn model(&self) -> Model {
        let usual = || store().find(models::DEFAULT).expect("offered");
        store().find(&self.model).unwrap_or_else(usual)
    }

    /// The models these settings need that aren't on this Mac.
    pub fn missing(&self) -> Vec<Model> {
        let voice = self.speakers.then(|| store().find(models::VOICE)).flatten();
        [self.model()].into_iter().chain(voice).filter(|m| !store().is_stored(m)).collect()
    }
}

pub fn get(cx: &App) -> &Settings {
    cx.global::<Settings>()
}

/// Changes the settings, keeps them, and shows the change everywhere.
pub fn change(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    let settings = cx.global_mut::<Settings>();
    let before = settings.clone();
    f(settings);
    if *settings != before {
        if let Err(e) = files::save(FILE, settings) {
            eprintln!("couldn't save the settings: {e:#}");
        }
        cx.refresh_windows();
    }
}

/// Eight random digits.
pub fn new_code() -> std::io::Result<String> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes)?;
    Ok(format!("{:08}", u64::from_ne_bytes(bytes) % 100_000_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_an_earlier_version_still_load() {
        let old = r#"{"source":"Media","microphone":null,"app":null,"play_along":true,
            "options":{"language":"es","clean":false},"speakers":true,"model":"LargeQ8","device":"Gpu","speed":1.5}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((s.model.as_str(), s.source, s.speed), ("cohere-transcribe-2.0/Q8_0", Source::Media, 1.5));
        assert_eq!(s.text_size, 16.0);
    }
}
