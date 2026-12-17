//! Programs that use the app: doing what they ask, and asking the user before recording.
use crate::document::{Document, Phase, Sound};
use crate::i18n::{fill, tr};
use crate::settings;
use crate::ui::theme::{self, icon};
use crate::workspace::Workspace;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogFooter, DialogId};
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::{Duration, Instant};
use transcriber_api::ops::{Job, JobState, Recording};
use transcriber_api::{Answer, Call, Refusal, Reply, Server, Source};
use transcriber_audio::apps::{self, Target};
use transcriber_core::language;
use transcriber_engine::history::{self, Contents, Entry, Kind};
use transcriber_engine::session;

const TO_ANSWER: Duration = Duration::from_secs(60);
/// A click meant for something else can't say yes to a question that has just appeared.
const TOO_SOON: Duration = Duration::from_millis(900);
const JOBS: usize = 50;

/// The server, while it's on.
pub struct Api {
    /// Where it will listen.
    pub port: u16,
    pub server: Option<Server>,
    pub error: Option<String>,
}

impl Default for Api {
    fn default() -> Self {
        Self { port: transcriber_api::port(), server: None, error: None }
    }
}

impl Global for Api {}

/// A recording that a program wants, waiting for the user.
pub struct Asking {
    source: Source,
    name: String,
    client: String,
    reply: Reply<Recording>,
    pub since: Instant,
    dialog: DialogId,
}

fn gone<T>() -> Answer<T> {
    Err(Refusal::new(404, "there's no job with that id"))
}

impl Workspace {
    /// Turns the server on or off as the settings say, and does what it's asked.
    pub fn serve_programs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = settings::get(cx).api;
        let api = cx.default_global::<Api>();
        if !on {
            (api.server, api.error) = (None, None);
        } else if api.server.is_none() && api.error.is_none() {
            match transcriber_api::key().and_then(|key| Server::start(api.port, key)) {
                Ok(server) => api.server = Some(server),
                Err(e) => api.error = Some(format!("{e:#}")),
            }
        }
        let call = api.server.as_ref().and_then(|s| s.calls.try_recv().ok());
        if let Some(call) = call {
            self.answer(call, window, cx);
        }
        if self.asking.as_ref().is_some_and(|a| a.since.elapsed() > TO_ANSWER) {
            self.say(false, window, cx); // no answer is a no
        }
    }

    pub fn answer(&mut self, call: Call, window: &mut Window, cx: &mut Context<Self>) {
        match call {
            Call::Transcribe { path, language, client, reply } => {
                let _ = reply.send(self.transcribe_for(path, language, client, window, cx));
            }
            Call::Job { id, reply } => drop(reply.send(self.job(&id, cx))),
            Call::CancelJob { id, reply } => {
                if let Some((_, document)) = self.jobs.iter().find(|j| j.0 == id) {
                    document.update(cx, |d, cx| d.stop(cx));
                }
                let _ = reply.send(self.job(&id, cx));
            }
            Call::Rename { id, title, reply } => {
                self.rename(&id, &title, cx);
                let _ = reply.send(Ok(()));
            }
            Call::Move { id, folder, reply } => {
                let moved = history::move_to(&id, folder.as_deref());
                let _ = reply.send(moved.map_err(|e| Refusal::new(404, format!("{e:#}"))));
                self.look_up(cx);
            }
            Call::NameSpeaker { id, speaker, name, reply } => {
                let _ = reply.send(self.name_speaker(&id, speaker, &name, cx));
            }
            Call::Record { source, client, reply } => self.ask_to_record(source, client, reply, window, cx),
            Call::StopRecording { reply } => {
                // only what a program started: not the user's own recordings
                let theirs = self.live(cx).filter(|d| d.read(cx).client.is_some());
                let _ = reply.send(match theirs {
                    Some(document) => {
                        document.update(cx, |d, cx| d.stop(cx));
                        Ok(Recording { transcript_id: document.read(cx).entry.id.clone(), recording: false })
                    }
                    None => Err(Refusal::new(404, "no program has a recording under way")),
                });
            }
        }
    }

    fn transcribe_for(
        &mut self,
        path: std::path::PathBuf,
        language: Option<String>,
        client: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Answer<Job> {
        let s = settings::get(cx).clone();
        if !s.missing().is_empty() {
            return Err(Refusal::new(
                409,
                "the speech model isn't on this Mac yet; the user can download it in the app",
            ));
        }
        let mut options = s.options.clone();
        options.language = language.or(options.language);
        if options.language.as_deref().is_some_and(|l| language::for_model(l, &s.model().languages).is_none()) {
            return Err(Refusal::new(400, "the model in use doesn't know that language"));
        }
        let entry = Entry::for_file(&path, &s.model().id, &options).map_err(|e| Refusal::new(400, format!("{e:#}")))?;
        let known = history::find(&entry.id);
        // one that is open but was left unfinished goes on, as it would from the library
        let open = self.open_document(&entry.id, cx).filter(|d| d.read(cx).is_running() || d.read(cx).entry.complete);
        let document = match (open, known) {
            (Some(open), _) => open,
            (None, Some(known)) if known.complete => cx.new(|cx| Document::open(known, cx)),
            (None, known) => {
                let entry = Entry { audio: Some(path.clone()), kind: Kind::File, ..known.unwrap_or(entry) };
                let id = entry.id.clone();
                let document = cx.new(|cx| Document::start(entry, Sound::File(path), false, options.language, cx));
                self.watch(&document, window, cx);
                self.running.push(document.clone());
                if self.current.as_ref().is_some_and(|c| c.read(cx).entry.id == id) {
                    self.show(Some(document.clone()), window, cx);
                }
                document
            }
        };
        document.update(cx, |d, _| d.client = Some(client));
        self.next_job += 1;
        let id = format!("job-{}", self.next_job);
        self.jobs.push((id.clone(), document));
        if self.jobs.len() > JOBS {
            self.jobs.remove(0);
        }
        self.job(&id, cx)
    }

    fn job(&self, id: &str, cx: &App) -> Answer<Job> {
        let Some((id, document)) = self.jobs.iter().find(|j| j.0 == id) else { return gone() };
        let d = document.read(cx);
        let (state, error) = match &d.problem {
            _ if d.phase != Phase::Idle => (JobState::Running, None),
            _ if d.entry.complete => (JobState::Done, None),
            Some(p) => (JobState::Failed, Some(p.text.to_string())),
            None => (JobState::Cancelled, None),
        };
        let progress = match state {
            JobState::Done => 1.0,
            _ => d.shared.read().progress.unwrap_or(0.0),
        };
        // what was done before it ended is kept, even if it was never on screen
        let words = !d.shared.read().segments.is_empty();
        let transcript_id =
            (state != JobState::Running && words || state == JobState::Done).then(|| d.entry.id.clone());
        Ok(Job { id: id.clone(), state, progress, transcript_id, error })
    }

    fn name_speaker(&mut self, id: &str, speaker: usize, name: &str, cx: &mut Context<Self>) -> Answer<()> {
        let unknown = || Refusal::new(404, "there's no speaker with that number");
        if let Some(document) = self.open_document(id, cx) {
            let shared = document.read(cx).shared.clone();
            if shared.read().speakers.get(speaker).is_none() {
                return Err(unknown());
            }
            shared.edit_speakers(|s, v| s.rename(speaker, name, v));
            document.update(cx, |d, cx| d.keep(cx));
            return Ok(());
        }
        let entry = history::find(id).ok_or_else(|| Refusal::new(404, "there's no transcript with that id"))?;
        let Contents { segments, mut speakers } = entry.load();
        speakers.get(speaker).ok_or_else(unknown)?;
        let mut voices = session::load_voices();
        speakers.rename(speaker, name, &mut voices);
        session::save_voices(&voices);
        history::save(entry, &Contents { segments, speakers }).map_err(|e| Refusal::new(500, format!("{e:#}")))
    }

    // ---- recording, only with a yes

    fn ask_to_record(
        &mut self,
        source: Source,
        client: String,
        reply: Reply<Recording>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let refusal = if self.live(cx).is_some() || self.asking.is_some() {
            Some(Refusal::new(409, "something is being recorded already, or waiting for the user's answer"))
        } else if !settings::get(cx).missing().is_empty() {
            Some(Refusal::new(409, "the speech model isn't on this Mac yet; the user can download it in the app"))
        } else {
            None
        };
        self.refresh_sources(cx);
        let name = match &source {
            Source::Microphone(None) => Some(tr("el micrófono", "the microphone").to_owned()),
            Source::Microphone(Some(id)) => self.microphones.iter().find(|m| m.id == *id).map(|m| m.name.clone()),
            Source::App(None) => Some(tr("todo lo que suena en esta Mac", "everything this Mac plays").to_owned()),
            Source::App(Some(id)) => apps::list().into_iter().find(|a| a.bundle_id == *id).map(|a| a.name),
        };
        let name = match (refusal, name) {
            (Some(refusal), _) => return drop(reply.send(Err(refusal))),
            (_, None) => return drop(reply.send(Err(Refusal::new(404, "there's no such source; see list_sources")))),
            (_, Some(name)) => name,
        };
        let with_me = matches!(source, Source::App(_)) && settings::get(cx).my_voice;
        let else_heard = crate::ui::home::what_else_is_heard(matches!(source, Source::App(Some(_))), cfg!(windows));
        let app = cx.entity();
        let since = Instant::now();
        let (who, what) = (client.clone(), name.clone());
        let dialog = window.open_dialog(cx, move |dialog, _, cx| {
            let left = TO_ANSWER.saturating_sub(since.elapsed()).as_secs();
            let soon = since.elapsed() < TOO_SOON;
            let (yes, no, closed) = (app.clone(), app.clone(), app.clone());
            dialog
                .title(fill(tr("¿Grabar {}?", "Record {}?"), &what))
                .w(px(440.))
                .overlay_closable(false)
                .on_close(move |_, window, cx| closed.update(cx, |this, cx| this.say(false, window, cx)))
                .child(
                    div()
                        .flex()
                        .gap(theme::space(3.))
                        .child(icon("circle-dot").flex_none().text_color(cx.theme().danger))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0() // so that the text wraps, rather than being cut
                                .flex()
                                .flex_col()
                                .gap(theme::space(2.))
                                .child(fill(
                                    tr(
                                        "Lo pide un programa que dice ser «{}». Si no se lo has pedido tú, di que no.",
                                        "A program that says it's “{}” wants this. If you didn't ask it to, say no.",
                                    ),
                                    &who,
                                ))
                                .when(with_me, |d| {
                                    d.child(tr(
                                        "Si estás en una llamada, también se grabará tu voz.",
                                        "If you're in a call, your voice will be recorded too.",
                                    ))
                                })
                                .children(else_heard)
                                .child(theme::note(
                                    fill(
                                        tr("Sin respuesta, será que no en {} s.", "With no answer, it's a no in {} s."),
                                        left,
                                    ),
                                    cx,
                                )),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("refuse-recording")
                                .outline()
                                .label(tr("No grabar", "Don't record"))
                                .on_click(move |_, window, cx| no.update(cx, |this, cx| this.say(false, window, cx))),
                        )
                        .child(
                            Button::new("allow-recording")
                                .primary()
                                .label(tr("Grabar esta vez", "Record this time"))
                                .disabled(soon)
                                .on_click(move |_, window, cx| yes.update(cx, |this, cx| this.say(true, window, cx))),
                        ),
                )
        });
        self.asking = Some(Asking { source, name, client, reply, since, dialog });
        cx.activate(true);
        window.activate_window();
        cx.notify();
    }

    /// The user's answer about a recording.
    fn say(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.take_if(|a| !yes || a.since.elapsed() >= TOO_SOON) else { return };
        window.close_dialog_by_id(asking.dialog, cx);
        if !yes || self.live(cx).is_some() {
            return drop(asking.reply.send(Err(Refusal::new(403, "the user said no"))));
        }
        let (kind, sound) = match asking.source {
            Source::Microphone(id) => (Kind::Microphone, Sound::Microphone(id)),
            Source::App(None) => (Kind::App, Sound::App(Target::System)),
            Source::App(Some(id)) => (Kind::App, Sound::App(Target::App(id))),
        };
        let name = match kind {
            Kind::Microphone => tr("Micrófono", "Microphone"),
            _ if matches!(sound, Sound::App(Target::System)) => tr("Todo el sistema", "Whole system"),
            _ => asking.name.as_str(),
        };
        let entry = Entry::for_live(self.live_name(name), kind, &settings::get(cx).model().id);
        let id = entry.id.clone();
        let document = self.begin(entry, sound, window, cx);
        document.update(cx, |d, _| d.client = Some(asking.client));
        let _ = asking.reply.send(Ok(Recording { transcript_id: id, recording: true }));
    }
}
