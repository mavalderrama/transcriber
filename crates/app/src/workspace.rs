//! The main window: the library beside the transcript at hand, and everything that starts one.
use crate::document::{Document, Event, Sound, finish_saving};
use crate::hub::hub;
use crate::i18n::{fill, size, tr};
use crate::outside::Asking;
use crate::settings::{self, Source};
use crate::skins::{Incoming, is_skin};
use crate::themes::is_theme_file;
use crate::ui::appearance::offer;
use crate::ui::inspector::Inspector;
use crate::ui::podcasts::Fetch;
use crate::ui::sidebar::FolderNamed;
use crate::ui::theme;
use crate::{link, when};
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use transcriber_audio::apps::{self, App as AudioApp};
#[cfg(feature = "snapshot")]
use transcriber_audio::call;
use transcriber_audio::mic::{self, Microphone};
use transcriber_audio::tab::{self, Refusal, TabRequest};
use transcriber_engine::history::{self, Entry, Folder, Kind, Named};
use transcriber_web::Live;

const TICK: Duration = Duration::from_millis(100);

pub struct Workspace {
    /// What is shown; `None` for the start screen.
    pub current: Option<Entity<Document>>,
    /// Everything being transcribed, shown or not.
    pub running: Vec<Entity<Document>>,
    pub inspector: Option<Entity<Inspector>>,
    pub entries: Vec<Entry>,
    pub search: Entity<InputState>,
    /// The entry whose title is being changed in the list.
    pub renaming: Option<(String, Entity<InputState>)>,
    /// The user's folders, in order.
    pub folders: Vec<Folder>,
    /// The folder whose name is being written.
    pub folder_named: Option<FolderNamed>,
    /// Transcripts, by id, whose name the model is thinking of.
    pub thinking: Vec<String>,
    pub list: ListState,
    /// What the list was last searched for.
    listed: String,
    pub microphones: Vec<Microphone>,
    pub apps: Vec<AudioApp>,
    pub fetch: Option<Fetch>,
    pub error: Option<SharedString>,
    /// Just the transcript, over the whole screen.
    pub full: bool,
    /// The window is too narrow for everything at once.
    pub narrow: bool,
    pub focus: FocusHandle,
    /// Tabs asking to be transcribed, once tabs are used.
    tabs: Option<Receiver<TabRequest>>,
    /// They couldn't be, so it isn't tried over and over.
    no_tabs: bool,
    /// What pages in a browser follow.
    pub in_browser: Vec<(WeakEntity<Document>, Arc<Live>)>,
    /// What programs asked to transcribe.
    pub jobs: Vec<(String, Entity<Document>)>,
    pub next_job: u64,
    /// A recording a program wants, waiting for a yes.
    pub asking: Option<Asking>,
    looks: u64,
    #[cfg(feature = "snapshot")]
    snapshot_in: Option<u32>,
}

/// What to transcribe.
pub enum Start {
    Live(Source),
    File {
        path: PathBuf,
        address: Option<String>,
        at: Option<f64>,
    },
    /// From the start, even if it was done before.
    Again(Entry),
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Buscar", "Search")));
        cx.subscribe(&search, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                this.look_up(cx);
            }
        })
        .detach();
        cx.observe(&hub(cx), |_, _, cx| cx.notify()).detach();
        // the rows may have another height now
        cx.observe_global::<theme::Look>(|this, cx| this.list.reset(this.rows(cx).len())).detach();
        cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        })
        .detach();
        cx.on_app_quit(|this, cx| {
            for document in this.documents() {
                document.update(cx, |d, _| d.keep_at_once());
            }
            finish_saving();
            // everything is on disk. A normal exit would have the engine tear down the GPU under models that are still
            // loaded or at work, which aborts.
            crate::platform::exit_now();
            #[allow(unreachable_code)]
            async {}
        })
        .detach();
        let mut this = Self {
            current: None,
            running: vec![],
            inspector: None,
            entries: vec![],
            search,
            renaming: None,
            folders: history::folders(),
            folder_named: None,
            thinking: vec![],
            listed: String::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            microphones: mic::list(),
            apps: apps::list(),
            fetch: None,
            error: None,
            full: false,
            narrow: false,
            focus: cx.focus_handle(),
            tabs: None,
            no_tabs: false,
            in_browser: vec![],
            jobs: vec![],
            next_job: 0,
            asking: None,
            looks: 0,
            #[cfg(feature = "snapshot")]
            snapshot_in: None,
        };
        this.entries = history::list();
        this.list.reset(this.rows(cx).len());
        this.focus.focus(window, cx);
        if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_file()) {
            this.start(Start::File { path, address: None, at: None }, window, cx);
        }
        #[cfg(feature = "snapshot")]
        this.begin_snapshot(window, cx);
        this
    }

    fn documents(&self) -> Vec<Entity<Document>> {
        let shown = self.current.iter().filter(|c| !self.running.contains(c));
        shown.chain(&self.running).cloned().collect()
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.serve_tabs(cx);
        self.serve_browser(window, cx);
        if let Some(request) = self.tabs.as_ref().and_then(|t| t.try_recv().ok()) {
            self.take_tab(request, window, cx);
        }
        let links = std::mem::take(&mut *link::OPENED.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(link) = links.last() {
            self.follow(link, window, cx);
        }
        self.serve_programs(window, cx);
        if self.fetch.is_some() || !self.running.is_empty() || self.asking.is_some() {
            cx.notify();
        }
        #[cfg(feature = "snapshot")]
        self.snapshot(window, cx);
    }

    pub fn refresh_sources(&mut self, cx: &mut Context<Self>) {
        self.microphones = mic::list();
        self.apps = apps::list();
        cx.notify();
    }

    // ---- the library

    /// The rows are others now, and the list stays where it was.
    pub fn relist(&mut self, cx: &mut Context<Self>) {
        let at = self.list.logical_scroll_top();
        self.list.reset(self.rows(cx).len());
        self.list.scroll_to(at);
        cx.notify();
    }

    /// Shows what matches the search, or everything.
    pub fn look_up(&mut self, cx: &mut Context<Self>) {
        self.looks += 1;
        let look = self.looks;
        let query = self.search.read(cx).value().to_string();
        let find = cx.background_spawn(async move {
            let found = if query.trim().is_empty() { history::list() } else { history::search(&query) };
            (found, history::folders(), query)
        });
        cx.spawn(async move |this, cx| {
            let (found, folders, query) = find.await;
            let _ = this.update(cx, |this, cx| {
                if this.looks == look {
                    (this.entries, this.folders) = (found, folders);
                    if std::mem::replace(&mut this.listed, query.clone()) != query {
                        this.list.scroll_to(ListOffset::default());
                    }
                    this.relist(cx);
                }
            });
        })
        .detach();
    }

    /// The document for an entry, if it's open.
    pub fn open_document(&self, id: &str, cx: &App) -> Option<Entity<Document>> {
        self.documents().into_iter().find(|d| d.read(cx).entry.id == id)
    }

    pub fn show(&mut self, document: Option<Entity<Document>>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.current.take().filter(|old| Some(old) != document.as_ref()) {
            old.update(cx, |d, cx| {
                if !d.is_running() && d.player.as_ref().is_some_and(|p| p.is_playing()) {
                    d.toggle_play(cx);
                }
                if !d.is_running() {
                    d.keep_if_changed(cx);
                }
            });
        }
        self.inspector = document.as_ref().map(|d| cx.new(|cx| Inspector::new(d.clone(), window, cx)));
        self.current = document;
        if self.full && self.current.is_none() {
            self.toggle_full(window, cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.open_document(&entry.id, cx).unwrap_or_else(|| {
            let document = cx.new(|cx| Document::open(entry, cx));
            self.watch(&document, window, cx);
            document
        });
        self.show(Some(document), window, cx);
    }

    pub fn watch(&mut self, document: &Entity<Document>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(document, window, |this, document, event, window, cx| match event {
            Event::Who(speaker) => {
                settings::change(cx, |s| s.inspector = true);
                if let Some(inspector) = this.inspector.clone() {
                    inspector.update(cx, |i, cx| i.look_at(*speaker, window, cx));
                }
            }
            Event::Kept => this.look_up(cx),
            Event::Finished => {
                this.running.retain(|d| d != document);
                let d = document.read(cx);
                if d.is_live() && d.entry.named == Named::App && settings::get(cx).name_them {
                    let id = d.entry.id.clone();
                    this.suggest_name(&id, Some(document), false, cx);
                }
                #[cfg(feature = "snapshot")]
                this.snapshot_soon(cx);
                cx.notify();
            }
        })
        .detach();
    }

    pub fn rename(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        match self.open_document(id, cx) {
            Some(document) => document.update(cx, |d, cx| d.rename(name, cx)),
            None => {
                if let Err(e) = history::rename(id, name) {
                    self.error = Some(format!("{e:#}").into());
                }
                self.look_up(cx);
            }
        }
    }

    pub fn ask_to_delete(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.entity();
        let recorded = entry.recording().exists();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, entry) = (app.clone(), entry.clone());
            let what = if recorded {
                tr(
                    "Se borrarán el texto y la grabación. No se puede deshacer.",
                    "The text and the recording will be deleted. This can't be undone.",
                )
            } else {
                tr(
                    "Se borrará el texto. El archivo original se queda donde está.",
                    "The text will be deleted. The original file stays where it is.",
                )
            };
            dialog
                .title(fill(tr("¿Borrar «{}»?", "Delete “{}”?"), &entry.name))
                .w(px(420.))
                .child(theme::note(what, cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel")
                                .label(tr("Cancelar", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("delete").danger().label(tr("Borrar", "Delete")).on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                app.update(cx, |this, cx| this.delete(&entry.id, window, cx));
                            },
                        )),
                )
        });
    }

    fn delete(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.open_document(id, cx) {
            document.update(cx, |d, cx| d.discard(cx));
            self.running.retain(|d| *d != document);
            if self.current.as_ref() == Some(&document) {
                self.current = None;
                self.show(None, window, cx);
            }
        }
        if let Err(e) = history::delete(id) {
            self.error = Some(format!("{e:#}").into());
        }
        self.look_up(cx);
    }

    // ---- starting

    /// Something live is being transcribed: only one at a time can be.
    pub fn live(&self, cx: &App) -> Option<Entity<Document>> {
        self.running.iter().find(|d| d.read(cx).is_live()).cloned()
    }

    pub fn start(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        if matches!(start, Start::Live(_)) && self.live(cx).is_some() {
            return;
        }
        let s = settings::get(cx).clone();
        if let Start::File { path, .. } = &start
            && let Ok(entry) = Entry::for_file(path, &s.model().id, &s.options)
            && let Some(known) = history::find(&entry.id).filter(|e| e.complete)
        {
            // it was done before, and may have been moved since
            return self.open_entry(Entry { audio: Some(path.clone()), ..known }, window, cx);
        }
        if !s.missing().is_empty() {
            return self.ask_to_download(start, window, cx);
        }
        let model = s.model().id;
        let (entry, sound) = match start {
            Start::Live(Source::Microphone) => {
                let name = self.live_name(tr("Micrófono", "Microphone"));
                (Entry::for_live(name, Kind::Microphone, &model), Sound::Microphone(s.microphone.clone()))
            }
            Start::Live(Source::App) => {
                let name = s.app.as_ref().map_or(tr("Todo el sistema", "Whole system"), |a| a.1.as_str());
                (Entry::for_live(self.live_name(name), Kind::App, &model), Sound::App(s.target()))
            }
            Start::Live(_) => return, // the extension starts tabs, and files come with their path
            Start::File { path, address, at } => {
                let entry = match Entry::for_file(&path, &model, &s.options) {
                    Ok(entry) => entry,
                    Err(e) => {
                        self.error = Some(format!("{}: {e:#}", path.display()).into());
                        return cx.notify();
                    }
                };
                // one that was interrupted carries on
                let known = history::find(&entry.id).filter(|_| !s.play_along);
                let kind = if address.is_some() { Kind::Podcast } else { Kind::File };
                let entry = Entry { audio: Some(path.clone()), kind, address, ..known.unwrap_or(entry) };
                let document = self.begin(entry, Sound::File(path), window, cx);
                return document.update(cx, |d, _| d.seek_when_ready = at);
            }
            Start::Again(entry) => {
                let Some(path) = entry.audio.clone() else { return };
                let fresh = Entry::for_file(&path, &model, &s.options);
                let Ok(fresh) = fresh else { return };
                // with another model it's another transcript; with the same one, it takes its place
                let entry = Entry {
                    folder: history::find(&entry.id).and_then(|e| e.folder), // it may have been moved since it was opened
                    name: entry.name,
                    named: entry.named,
                    before: entry.before,
                    kind: Kind::File,
                    address: entry.address,
                    chunks: 0,
                    ..fresh
                };
                if let Some(open) = self.open_document(&entry.id, cx) {
                    open.update(cx, |d, cx| d.discard(cx));
                }
                (entry, Sound::File(path))
            }
        };
        self.begin(entry, sound, window, cx);
    }

    pub fn live_name(&self, source: &str) -> String {
        format!("{source}, {}", when::time(when::now()))
    }

    pub fn begin(
        &mut self,
        entry: Entry,
        sound: Sound,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Document> {
        let document = {
            let along = settings::get(cx).play_along;
            cx.new(|cx| Document::start(entry, sound, along, None, cx))
        };
        self.watch(&document, window, cx);
        self.running.push(document.clone());
        self.show(Some(document.clone()), window, cx);
        document
    }

    /// Records from the source last used, or stops recording.
    pub fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.live(cx) {
            Some(document) => document.update(cx, |d, cx| d.stop(cx)),
            None => {
                let source = settings::get(cx).source;
                let source = if source == Source::App { Source::App } else { Source::Microphone };
                self.start(Start::Live(source), window, cx);
            }
        }
    }

    pub fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: None };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| this.open_paths(paths, window, cx));
            }
        })
        .detach();
    }

    pub fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths {
            if is_theme_file(&path) || is_skin(&path) {
                offer(Incoming::open(&path), window, cx);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf")) {
                hub(cx).update(cx, |hub, cx| hub.import(path, cx));
            } else {
                self.start(Start::File { path, address: None, at: None }, window, cx);
            }
        }
    }

    fn ask_to_download(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
        let missing = settings::get(cx).missing();
        let total: u64 = missing.iter().map(|m| m.bytes).sum();
        let app = cx.entity();
        let start = std::rc::Rc::new(std::cell::Cell::new(Some(start)));
        let handle = window.window_handle();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, missing, start) = (app.clone(), missing.clone(), start.clone());
            let rows = missing.iter().map(|m| theme::fact(m.name.clone(), size(m.bytes), cx));
            dialog
                .title(tr("Falta descargar el modelo", "The model isn't here yet"))
                .w(px(440.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme::space(3.))
                        .child(theme::note(
                            tr(
                                "Se descarga una vez y después funciona sin conexión. Tu audio no sale de esta Mac.",
                                "It's downloaded once, and then works offline. Your audio stays on this Mac.",
                            ),
                            cx,
                        ))
                        .children(rows),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel")
                                .label(tr("Cancelar", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("download")
                                .primary()
                                .label(fill(tr("Descargar {}", "Download {}"), size(total)))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let (app, start) = (app.clone(), start.take());
                                    let then = move |cx: &mut App| {
                                        let _ = handle.update(cx, |_, window, cx| {
                                            if let Some(start) = start {
                                                app.update(cx, |this, cx| this.start(start, window, cx));
                                            }
                                        });
                                    };
                                    hub(cx).update(cx, |hub, cx| {
                                        hub.download(missing.clone(), Some(Box::new(then)), cx);
                                    });
                                }),
                        ),
                )
        });
    }

    // ---- Chrome's tabs, and links

    /// Lets the Chrome extension send tabs.
    /// Receives tabs from the extension, once it has a code.
    fn serve_tabs(&mut self, cx: &mut Context<Self>) {
        if self.tabs.is_some() || self.no_tabs {
            return;
        }
        let Some(code) = settings::get(cx).tab_code.clone() else { return }; // the extension isn't used
        match tab::serve(code) {
            Ok(tabs) => self.tabs = Some(tabs),
            Err(e) => {
                self.no_tabs = true;
                self.error =
                    Some(format!("{}: {e:#}", tr("No se pueden recibir pestañas", "Can't receive tabs")).into())
            }
        }
    }

    pub fn take_tab(
        &mut self,
        request: TabRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Document>> {
        if self.live(cx).is_some() {
            request.refuse(Refusal::Busy);
            return None;
        }
        settings::change(cx, |s| s.source = Source::Tab);
        if !settings::get(cx).missing().is_empty() {
            request.refuse(Refusal::Models);
            cx.activate(true);
            self.ask_to_download(Start::Live(Source::Tab), window, cx);
            return None;
        }
        let name = if request.title.is_empty() { self.live_name(tr("Pestaña", "Tab")) } else { request.title.clone() };
        let entry = Entry::for_live(name, Kind::Tab, &settings::get(cx).model().id);
        let (capture, audio) = request.accept();
        Some(self.begin(entry, Sound::Tab(capture, audio), window, cx))
    }

    /// Applies a link. What it names is only downloaded after asking.
    fn follow(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        // a file opened with the app, from the Finder
        if let Some(path) =
            url::Url::parse(link).ok().filter(|u| u.scheme() == "file").and_then(|u| u.to_file_path().ok())
        {
            cx.activate(true);
            return self.open_paths(vec![path], window, cx);
        }
        let mut media = None;
        settings::change(cx, |s| media = link::read(link, s));
        if let Some((address, at)) = media {
            self.confirm_address(address, at, window, cx);
        }
        cx.activate(true);
    }

    pub fn toggle_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.full = !self.full && self.current.is_some();
        if window.is_fullscreen() != self.full {
            window.toggle_fullscreen();
        }
        cx.notify();
    }
}

#[cfg(feature = "snapshot")]
impl Workspace {
    fn begin_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var_os("TRANSCRIBER_SNAPSHOT").is_none() {
            return;
        }
        if let Some(query) = std::env::var_os("TRANSCRIBER_SEARCH") {
            self.search.update(cx, |s, cx| s.set_value(query.to_string_lossy().into_owned(), window, cx));
            self.look_up(cx);
        }
        if std::env::var_os("TRANSCRIBER_NAME").is_some()
            && let Some(entry) = self.entries.first().cloned()
        {
            self.suggest_name(&entry.id, None, true, cx);
        }
        // addresses of pages, for trying them in a browser
        for _ in 0..std::env::var("TRANSCRIBER_INVITE").ok().and_then(|n| n.parse().ok()).unwrap_or(0) {
            println!("page: {}", crate::browser::invite(cx).unwrap_or_default());
        }
        match std::env::var("TRANSCRIBER_LISTEN").ok() {
            None if self.running.is_empty() => {
                if std::env::var_os("TRANSCRIBER_OPEN").is_some()
                    && let Some(entry) = self.entries.first().cloned()
                {
                    self.open_entry(entry, window, cx);
                }
                self.snapshot_soon(cx);
            }
            // a recording as it looks, with the latest transcript's words: nothing is listened to
            Some(demo) if demo == "demo" => {
                let Some(entry) = self.entries.first().cloned() else { return };
                self.open_entry(entry, window, cx);
                if let Some(document) = self.current.clone() {
                    document.update(cx, |d, _| {
                        d.shared.edit(|t| t.finished = false);
                        let state = match std::env::var("TRANSCRIBER_VOICE").as_deref() {
                            Ok("heard") => call::State::Heard,
                            Ok("out") => call::State::LeftOut,
                            Ok("denied") => call::State::Denied,
                            _ => call::State::NoCall,
                        };
                        d.voice.set(state);
                        (d.entry.kind, d.phase) = (Kind::App, crate::document::Phase::Running);
                    });
                    self.running.push(document);
                }
                self.snapshot_soon(cx);
            }
            // a picture while it listens, rather than after
            Some(seconds) if seconds != "tab" => {
                self.start(Start::Live(Source::App), window, cx);
                self.snapshot_in = seconds.parse().ok().map(|s: u32| s * 10);
            }
            _ => {}
        }
    }

    fn snapshot_soon(&mut self, cx: &App) {
        self.snapshot_in =
            Some(if settings::get(cx).translate_to.is_some() || !self.thinking.is_empty() { 100 } else { 20 });
    }

    fn snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = std::env::var_os("TRANSCRIBER_SNAPSHOT") else { return };
        let Some(n) = &mut self.snapshot_in else { return };
        *n = n.saturating_sub(1);
        match *n {
            0 => {
                let other = std::env::var_os("TRANSCRIBER_SETTINGS")
                    .and_then(|_| cx.windows().into_iter().find(|w| *w != window.window_handle()));
                let saved = match other {
                    Some(w) => w.update(cx, |_, window, _| window.render_to_image()).and_then(|i| i),
                    None => window.render_to_image(),
                };
                println!("snapshot: {:?}", saved.and_then(|i| Ok(i.save(&path)?)));
                cx.quit();
            }
            10 => match std::env::var("TRANSCRIBER_SNAPSHOT_DIALOG").as_deref() {
                Ok("podcast") => self.find_podcast(window, cx),
                Ok("consent") => {
                    let (reply, _) = tokio::sync::oneshot::channel();
                    let source = transcriber_api::Source::App(None);
                    self.answer(transcriber_api::Call::Record { source, client: "Claude".into(), reply }, window, cx);
                }
                Ok("delete") => self.ask_to_delete(self.entries[0].clone(), window, cx),
                _ => {
                    if let Ok(page) = std::env::var("TRANSCRIBER_SETTINGS") {
                        crate::ui::settings::open(crate::ui::settings::numbered(page.parse().unwrap_or(0)), cx);
                    }
                }
            },
            _ => {}
        }
    }
}
