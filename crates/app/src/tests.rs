//! Using the app as a person would: clicks and keys on a window that isn't shown.
mod actions;
mod folders;
mod programs;

use crate::document::{Document, Sound};
use crate::platform::KEYS;
use crate::settings::{self, Source, View};
use crate::skins::{self, Incoming, Side};
use crate::ui::appearance::{AppearancePage, offer};
use crate::ui::colour::{contrast, hex};
use crate::ui::theme;
use crate::workspace::Workspace;
use gpui_kit::component::WindowExt;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, Focusable, TestAppContext, Window, px, size};
use std::cell::Cell;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use transcriber_api::Call;
use transcriber_core::types::{Segment, Word};
use transcriber_engine::history::{self, Contents, Entry, Kind};

/// The library is one for the whole process, so these tests take turns with it.
fn library() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        // SAFETY: done once, before any of these tests reads the environment.
        unsafe {
            std::env::set_var("TRANSCRIBER_HOME", home.path());
            std::env::set_var("TRANSCRIBER_LANG", "es");
        }
        home
    });
    for e in history::list() {
        history::delete(&e.id).unwrap();
    }
    for left in ["settings.json", "voices.json", "history/folders.json"] {
        let _ = std::fs::remove_file(transcriber_engine::files::folder().join(left));
    }
    let _ = std::fs::remove_dir_all(skins::skins_folder());
    let _ = std::fs::remove_dir_all(skins::themes_folder());
    write_skin("mirrored", MIRRORED);
    turn
}

fn keep(id: &str, name: &str, text: &str, at: u64) {
    let word = |(i, w): (usize, &str)| Word { speaker: Some(i % 2), ..Word::new(w, i as f64, i as f64 + 0.9) };
    let words: Vec<Word> = text.split(' ').enumerate().map(word).collect();
    let segments = vec![Segment { start: 0.0, end: 9.0, text: text.into(), words, language: Some("es".into()) }];
    let entry = Entry {
        id: id.into(),
        name: name.into(),
        created_at: crate::when::now() - at,
        duration: 9.0,
        complete: true,
        ..Default::default()
    };
    history::save(entry, &Contents { segments, ..Default::default() }).unwrap();
}

thread_local!(static SKIN: Cell<Option<&'static str>> = const { Cell::new(None) });

/// Everything on the other side, for a skin that has it so.
const MIRRORED: &str = "id = \"mirrored\"\nname = \"Al revés\"\nversion = \"1\"\n[ui]\nsidebar_position = \"right\"\n\
    player_position = \"top\"\nhome = \"list\"\nwave = \"line\"\nspeaker_label = \"pill\"\ndensity = \"compact\"\n";

fn write_skin(id: &str, text: &str) {
    transcriber_engine::files::write(&skins::skins_folder().join(id).join("skin.toml"), text.as_bytes()).unwrap();
}

/// The same tests with every skin: none may take away what can be done.
macro_rules! in_every_skin {
    ($($test:ident),*) => {
        mod in_every_skin {
            $(mod $test {
                use gpui_kit::TestAppContext;

                fn with(skin: Option<&'static str>, cx: &mut TestAppContext) {
                    crate::tests::SKIN.set(skin);
                    crate::tests::$test(cx);
                    crate::tests::SKIN.set(None);
                }

                #[gpui_kit::test]
                fn none(cx: &mut TestAppContext) {
                    with(None, cx);
                }

                #[gpui_kit::test]
                fn papel(cx: &mut TestAppContext) {
                    with(Some("transcriber.papel"), cx);
                }

                #[gpui_kit::test]
                fn terminal(cx: &mut TestAppContext) {
                    with(Some("transcriber.terminal"), cx);
                }

                #[gpui_kit::test]
                fn mirrored(cx: &mut TestAppContext) {
                    with(Some("mirrored"), cx);
                }
            })*
        }
    };
}

in_every_skin!(
    the_library_is_opened_searched_and_renamed,
    panels_and_views_answer_to_the_keyboard,
    the_first_use_offers_models_and_the_start_screen_sources,
    nothing_is_recorded_without_a_yes,
    transcripts_are_put_in_folders,
    a_call_is_named_when_it_ends
);
use folders::{a_call_is_named_when_it_ends, transcripts_are_put_in_folders};

struct Screen<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    app: Entity<Workspace>,
}

impl<'a> Screen<'a> {
    fn open(cx: &'a mut TestAppContext, welcomed: bool) -> Self {
        cx.update(crate::begin);
        cx.update(|cx| {
            settings::change(cx, |s| (s.welcomed, s.skin) = (welcomed, SKIN.get().map(Into::into)));
            theme::apply(None, cx);
        });
        let mut app = None;
        let window = cx.open_window(size(px(1180.), px(780.)), |window, cx| {
            let view = cx.new(|cx| Workspace::new(window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let mut screen = Self { cx, window: window.into(), app: app.unwrap() };
        screen.settle();
        screen
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        self.cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap()
    }

    /// Lets time pass, with what it brings.
    fn pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
        self.with(|window, cx| window.render_frame(cx));
    }

    fn settle(&mut self) {
        for _ in 0..6 {
            self.pass(Duration::from_millis(120));
        }
    }

    fn click(&mut self, id: &'static str) {
        self.with(|window, cx| window.click(id, cx));
        self.settle();
    }

    fn click_at(&mut self, id: (&'static str, usize)) {
        self.with(|window, cx| window.click(id, cx));
        self.settle();
    }

    fn press(&mut self, key: &str) {
        self.with(|window, cx| window.press(key, cx));
        self.settle();
    }

    fn type_in(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }

    fn app<T>(&mut self, f: impl FnOnce(&mut Workspace, &mut Window, &mut gpui_kit::Context<Workspace>) -> T) -> T {
        let app = self.app.clone();
        self.with(|window, cx| app.update(cx, |this, cx| f(this, window, cx)))
    }

    fn titles(&mut self) -> Vec<String> {
        self.app(|this, _, _| this.entries.iter().map(|e| e.name.clone()).collect())
    }

    fn shown(&mut self) -> Option<String> {
        self.app(|this, _, cx| this.current.as_ref().map(|d| d.read(cx).entry.name.clone()))
    }
}

fn the_library_is_opened_searched_and_renamed(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    keep("b", "Clase", "hola a todos.", 20);
    let mut s = Screen::open(cx, true);
    assert_eq!((s.titles(), s.shown()), (vec!["Reunión".into(), "Clase".into()], None));
    s.click_at(("entry", 1));
    assert_eq!(s.shown().as_deref(), Some("Clase"));

    // the title, in place
    s.click("title");
    s.press("secondary-a");
    s.type_in("Clase de historia");
    s.press("enter");
    assert_eq!(s.titles(), ["Reunión", "Clase de historia"]);
    assert_eq!(history::find("b").unwrap().name, "Clase de historia");
    // and the space bar, while writing it, is a space
    s.click("title");
    s.press("escape");
    assert_eq!(s.shown().as_deref(), Some("Clase de historia"));

    s.press(KEYS.find);
    s.type_in("presupuesto");
    s.settle();
    assert_eq!(s.titles(), ["Reunión"]);
    s.press(KEYS.new);
    assert_eq!(s.shown(), None);
}

fn panels_and_views_answer_to_the_keyboard(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let state = |s: &mut Screen| s.with(|_, cx| (settings::get(cx).sidebar, settings::get(cx).inspector));
    assert_eq!(state(&mut s), (true, false));
    s.press(KEYS.sidebar);
    s.press(KEYS.inspector);
    assert_eq!(state(&mut s), (false, true));
    s.press(KEYS.sidebar);
    s.click("timeline");
    assert_eq!(s.with(|_, cx| settings::get(cx).view), View::Timeline);
    s.press(KEYS.copy_text);
    let copied = s.cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.contains("presupuesto"), "{copied}");
}

#[gpui_kit::test]
fn a_transcript_can_be_read_while_another_is_made(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    let running = s.app(|this, window, cx| {
        let entry = Entry::for_live("En vivo".into(), Kind::Tab, "m");
        // there's no model here, so it stays getting ready until it fails
        let document = cx.new(|cx| Document::start(entry, Sound::Microphone(None), false, None, cx));
        this.watch(&document, window, cx);
        this.running.push(document.clone());
        this.show(Some(document.clone()), window, cx);
        document
    });
    assert_eq!(s.shown().as_deref(), Some("En vivo"));
    s.with(|window, cx| window.render_frame(cx));
    s.app(|this, window, cx| {
        let entry = this.entries[0].clone();
        this.open_entry(entry, window, cx);
    });
    assert_eq!(s.shown().as_deref(), Some("Reunión"));
    // without a model it ends by itself, saying why and what to do
    for _ in 0..50 {
        s.settle();
        std::thread::sleep(Duration::from_millis(10));
        if s.app(|this, _, _| this.running.is_empty()) {
            break;
        }
    }
    let problem = s.with(|_, cx| running.read(cx).problem.clone());
    assert_eq!(problem.unwrap().fix, Some(crate::document::Fix::Models));
}

fn the_first_use_offers_models_and_the_start_screen_sources(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, false);
    s.click_at(("suggested", 1));
    assert_eq!(s.with(|_, cx| settings::get(cx).model().id), "parakeet-ultra/Q8_0");
    s.click("welcome-later");
    assert!(s.with(|_, cx| settings::get(cx).welcomed));
    for (card, source) in [("app", Source::App), ("media", Source::Media), ("mic", Source::Microphone)] {
        s.click(card);
        assert_eq!(s.with(|_, cx| settings::get(cx).source), source);
    }
    // recording without the model asks to get it, and records nothing
    s.click("record");
    assert!(s.with(|window, cx| window.has_active_dialog(cx)) && s.app(|this, _, _| this.running.is_empty()));
}

/// Has a program ask to record, and returns where the answer will come.
fn ask(s: &mut Screen) -> tokio::sync::oneshot::Receiver<transcriber_api::Answer<transcriber_api::ops::Recording>> {
    let (reply, answer) = tokio::sync::oneshot::channel();
    // nothing is missing, so that it does get to ask
    for id in ["cohere-transcribe-2.0-nano/Q8_0", "voice"] {
        let store = transcriber_engine::models::store();
        let model = store.find(id).unwrap();
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::File::create(store.path(&model)).unwrap().set_len(model.bytes).unwrap();
    }
    s.app(|this, window, cx| {
        let call = Call::Record { source: transcriber_api::Source::App(None), client: "Claude".into(), reply };
        this.answer(call, window, cx);
    });
    s.with(|window, cx| window.render_frame(cx));
    answer
}

fn nothing_is_recorded_without_a_yes(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let refused = |r: Result<_, _>| matches!(r, Ok(Err(transcriber_api::Refusal { status: 403, .. })));

    // a click that was already on its way doesn't count, and neither does the return key
    let mut answer = ask(&mut s);
    s.with(|window, cx| window.click("allow-recording", cx));
    s.with(|window, cx| window.press("enter", cx));
    let early = answer.try_recv();
    assert!(early.is_err() || refused(early), "recorded without a deliberate yes");
    assert!(s.app(|this, _, _| this.running.is_empty()));
    if s.app(|this, _, _| this.asking.is_some()) {
        s.click("refuse-recording");
        assert!(refused(answer.try_recv()));
    }

    // escape is a no
    let mut answer = ask(&mut s);
    s.press("escape");
    assert!(refused(answer.try_recv()));

    // and so is no answer
    let mut answer = ask(&mut s);
    s.app(|this, _, _| this.asking.as_mut().unwrap().since -= Duration::from_secs(59));
    s.settle();
    assert!(answer.try_recv().is_err(), "answered before its time");
    s.app(|this, _, _| this.asking.as_mut().unwrap().since -= Duration::from_secs(2));
    s.settle();
    assert!(refused(answer.try_recv()));
    assert!(s.app(|this, _, _| this.running.is_empty() && this.asking.is_none()));
    assert!(!s.with(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn keys_meant_for_a_field_stay_there(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    s.press(KEYS.find);
    s.type_in("el");
    s.press("space");
    s.type_in("pre");
    let (text, focused) = s.app(|this, window, cx| {
        (this.search.read(cx).value().to_string(), this.search.focus_handle(cx).is_focused(window))
    });
    assert!(focused && text.starts_with("el") && text.ends_with("pre"), "{text:?}");
}

/// The gallery in a window of its own, as in the settings.
fn gallery(s: &mut Screen) -> (AnyWindowHandle, Entity<AppearancePage>) {
    let mut page = None;
    let window = s.cx.open_window(size(px(700.), px(4000.)), |window, cx| {
        let view = cx.new(|cx| AppearancePage::new(window, cx));
        page = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    (window.into(), page.unwrap())
}

#[gpui_kit::test]
fn a_skin_is_chosen_made_changed_and_left(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let before = s.with(|_, cx| theme::palette(cx));
    let (window, _page) = gallery(&mut s);
    let main = std::mem::replace(&mut s.window, window);
    s.settle();

    s.click("skin-transcriber.terminal");
    let now = s.with(|_, cx| (theme::look(cx).dark, theme::palette(cx)));
    assert!(now.0 && now.1 != before);

    // a new one starts from the one in use, and is the user's
    s.click("new-skin");
    let id = s.with(|_, cx| settings::get(cx).skin.clone()).unwrap();
    assert!(id.starts_with("terminal-cop"), "{id}"); // in either language
    let file = skins::skins_folder().join(&id).join("skin.toml");
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# Solo tiene tema oscuro"));

    s.click("sidebar_position-right");
    assert!(std::fs::read_to_string(&file).unwrap().contains("sidebar_position = \"right\""));
    assert_eq!(s.with(|_, cx| theme::look(cx).ui.sidebar_position), Side::Right);
    s.click("radius-more");
    s.click("radius-more");
    assert_eq!(s.with(|_, cx| f32::from(gpui_kit::component::ActiveTheme::theme(cx).radius)), 4.0);
    s.click("editor-undo"); // both at once
    assert_eq!(s.with(|_, cx| f32::from(gpui_kit::component::ActiveTheme::theme(cx).radius)), 0.0);
    s.click("editor-undo");
    assert_eq!(s.with(|_, cx| theme::look(cx).ui.sidebar_position), Side::Left);
    s.click("editor-done");

    // and the way out is always there
    s.window = main;
    s.with(|window, cx| window.dispatch_action(Box::new(crate::OriginalLook), cx));
    s.settle();
    assert_eq!(s.with(|_, cx| theme::palette(cx)), before);
    assert!(file.exists());
}

#[gpui_kit::test]
fn a_file_that_breaks_leaves_the_last_that_worked(cx: &mut TestAppContext) {
    let _turn = library();
    let red = |c: &str| {
        format!("id = \"x\"\nname = \"X\"\nversion = \"1\"\n[theme.custom]\n\"primary.background\" = \"{c}\"\n")
    };
    write_skin("x", &red("#990000"));
    let mut s = Screen::open(cx, true);
    s.with(|_, cx| theme::choose(cx, |s| s.skin = Some("x".into())));
    let accent = |s: &mut Screen| s.with(|_, cx| hex(theme::palette(cx).accent));
    assert_eq!(accent(&mut s), "#990000");
    write_skin("x", "id = \"x\"\nname = ");
    s.with(|_, cx| skins::reload(cx));
    assert_eq!(accent(&mut s), "#990000");
    let problem = s.with(|_, cx| skins::library(cx).problems[0].clone());
    assert_eq!(problem.line, Some(2));
    write_skin("x", &red("#007700"));
    s.with(|_, cx| skins::reload(cx));
    assert_eq!(accent(&mut s), "#007700");
    assert!(s.with(|_, cx| skins::library(cx).problems.is_empty()));
}

#[gpui_kit::test]
fn a_skin_cant_hide_a_recording(cx: &mut TestAppContext) {
    let _turn = library();
    // everything in one colour
    let keys = skins_colours().map(|k| format!("\"{k}\" = \"#777777\"\n")).collect::<String>();
    write_skin("hidden", &format!("id = \"hidden\"\nname = \"X\"\nversion = \"1\"\n[theme.custom]\n{keys}"));
    let mut s = Screen::open(cx, true);
    s.with(|_, cx| theme::choose(cx, |s| s.skin = Some("hidden".into())));
    let (p, c) = s.with(|_, cx| (theme::palette(cx), gpui_kit::component::ActiveTheme::theme(cx).colors));
    assert!(contrast(p.red, p.background) >= 2.99, "the mark of a recording");
    assert!(contrast(c.button_danger_foreground, c.button_danger) >= 3.99, "the button that stops it");
    assert!(
        contrast(p.text, p.background) >= 4.49 && contrast(c.popover_foreground, c.popover) >= 4.49,
        "the question"
    );
    assert!(contrast(c.button_primary_foreground, c.button_primary) >= 3.99, "and its answers");
}

fn skins_colours() -> impl Iterator<Item = &'static String> {
    crate::themes::COLOURS.iter()
}

#[gpui_kit::test]
fn a_theme_that_is_dropped_is_shown_before_it_is_kept(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let file = transcriber_engine::files::folder().join("mío.yaml");
    let scheme: String =
        (0..16).map(|i| format!("base{i:02X}: \"{:02x}{:02x}40\"\n", 255 - i * 15, 255 - i * 15)).collect();
    std::fs::write(&file, format!("scheme: Mío\n{scheme}")).unwrap();
    s.app(|this, window, cx| this.open_paths(vec![file.clone()], window, cx));
    s.settle();
    assert!(s.with(|window, cx| window.has_active_dialog(cx)) && s.with(|_, cx| skins::library(cx).themes.is_empty()));
    s.click("add");
    assert_eq!(s.with(|_, cx| settings::get(cx).light_theme.clone()).as_deref(), Some("Mío"));
    assert!(skins::themes_folder().join("mío.yaml").exists());

    // the same again: the user says whether it takes the other's place
    s.with(|window, cx| offer(Incoming::open(Path::new(&file)), window, cx));
    s.settle();
    s.click("add-copy");
    assert!(skins::themes_folder().join("mío 2.yaml").exists());
    s.with(|window, cx| offer(Incoming::open(Path::new("/nothing/x.json")), window, cx));
    s.settle();
    assert!(!s.with(|window, cx| window.has_active_dialog(cx)));
}

/// With `TRANSCRIBER_TIMES=1 cargo test --release`, how long an hour of words takes to draw.
#[gpui_kit::test]
fn an_hour_is_as_quick_with_a_skin(cx: &mut TestAppContext) {
    if std::env::var_os("TRANSCRIBER_TIMES").is_none() {
        return;
    }
    let _turn = library();
    let line = "el presupuesto sube otra vez y nadie sabe decir por qué.";
    keep("a", "Hora", &vec![line; 900].join(" "), 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    for skin in [None, Some("transcriber.papel"), Some("transcriber.terminal")] {
        let began = std::time::Instant::now();
        s.with(|_, cx| theme::choose(cx, |s| s.skin = skin.map(Into::into)));
        s.with(|window, cx| window.render_frame(cx));
        let first = began.elapsed();
        let began = std::time::Instant::now();
        for _ in 0..50 {
            s.with(|window, cx| window.render_frame(cx));
        }
        assert!(!s.app(|this, _, cx| this.current.as_ref().unwrap().read(cx).shown.is_empty()));
        println!("{skin:?}: changing to it {first:?}, then {:?} each", began.elapsed() / 50);
    }
}

#[gpui_kit::test]
fn the_extension_is_only_used_when_asked_for(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    s.click("tab");
    assert_eq!(s.with(|_, cx| settings::get(cx).source), Source::Tab);
    // choosing a tab is enough for the page: nothing listens for the extension until it's unfolded
    assert!(s.with(|_, cx| settings::get(cx).tab_code.is_none() && !crate::browser::is_on(cx)));
}

#[gpui_kit::test]
fn the_users_voice_is_shown_and_can_be_left_out(cx: &mut TestAppContext) {
    use transcriber_audio::call::State;
    let _turn = library();
    keep("a", "Llamada", "hola a todos.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    // a recording as it looks: nothing is listened to
    let document = s.app(|this, _, cx| {
        let document = this.current.clone().unwrap();
        document.update(cx, |d, _| {
            d.shared.edit(|t| t.finished = false);
            (d.entry.kind, d.phase) = (Kind::App, crate::document::Phase::Running);
        });
        this.running.push(document.clone());
        document
    });
    let voice = s.with(|_, cx| document.read(cx).voice.clone());
    assert!(voice.is_wanted());
    voice.set(State::Heard);
    s.settle();
    s.click("my-voice");
    assert!(!voice.is_wanted());
    voice.set(State::LeftOut);
    s.settle();
    s.click("my-voice");
    assert!(voice.is_wanted());
    // and it's the setting that says how the next ones start
    s.with(|_, cx| settings::change(cx, |s| (s.my_voice, s.my_name) = (false, "Ana".into())));
    assert_eq!(s.with(|_, cx| settings::get(cx).names().user), "Ana");
    let entry = history::list()[0].clone();
    let next = s.with(|_, cx| cx.new(|cx| Document::open(entry, cx)));
    assert!(!s.with(|_, cx| next.read(cx).voice.is_wanted()));
}
