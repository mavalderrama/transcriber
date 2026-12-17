//! What can be done with a transcript, and what the settings change.
use super::*;
use crate::document::Phase;
use crate::outside::Api;
use crate::ui::settings::{Page, SettingsWindow};
use crate::workspace::Start;
use gpui_kit::SharedString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use transcriber_engine::models::{DEFAULT, store};
use transcriber_engine::session;

/// Ten seconds of silence: nothing is heard if it's played.
pub(super) fn silence(path: &Path) {
    session::write_wav(path, &[0.0; 160_000]).unwrap();
}

/// A transcript with its sound.
fn keep_with_sound(id: &str, name: &str, text: &str) -> PathBuf {
    keep(id, name, text, 10);
    let entry = history::find(id).unwrap();
    let path = entry.recording();
    silence(&path);
    let contents = entry.load();
    history::save(Entry { audio: Some(path.clone()), kind: Kind::Microphone, ..entry }, &contents).unwrap();
    path
}

pub(super) fn document(s: &mut Screen) -> Entity<Document> {
    s.app(|this, _, _| this.current.clone().unwrap())
}

pub(super) fn open(s: &mut Screen, id: &str) {
    let entry = history::find(id).unwrap();
    s.app(|this, window, cx| this.open_entry(entry, window, cx));
    s.settle();
}

/// Waits for what is done in other threads.
pub(super) fn until(s: &mut Screen, what: &str, mut done: impl FnMut(&mut Screen) -> bool) {
    for _ in 0..200 {
        if done(s) {
            return;
        }
        s.pass(Duration::from_millis(120));
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never: {what}");
}

impl Screen<'_> {
    fn click_on(&mut self, id: String) {
        self.with(|window, cx| window.click(SharedString::from(id), cx));
        self.settle();
    }

    fn asks(&mut self) -> bool {
        self.with(|window, cx| window.has_active_dialog(cx))
    }

    /// From here on, what is done is done in the settings, at a page. They're tall, so that nothing is out of reach.
    pub(super) fn open_settings(&mut self, page: Page) -> Entity<SettingsWindow> {
        let mut view = None;
        let window = self.cx.open_window(size(px(820.), px(4000.)), |window, cx| {
            let settings = cx.new(|cx| SettingsWindow::new(page, window, cx));
            view = Some(settings.clone());
            gpui_kit::base::Root::new(settings, window, cx)
        });
        self.window = window.into();
        self.settle();
        view.unwrap()
    }
}

// ---- a transcript

#[gpui_kit::test]
fn a_transcript_is_exported_where_chosen(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión 1/2", "el presupuesto sube.", 10);
    let to = tempfile::tempdir().unwrap();
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    for (extension, has) in [("txt", "presupuesto"), ("srt", "-->"), ("json", "\"start\"")] {
        let document = document(&mut s);
        if extension == "txt" {
            s.press(KEYS.export);
        } else {
            s.with(|_, cx| document.update(cx, |d, cx| d.export(extension, cx)));
        }
        let path = to.path().join(format!("salida.{extension}"));
        s.cx.simulate_new_path_selection(|_| Some(path.clone()));
        s.settle();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(has), "{extension}: {text}");
    }
    // nowhere, and somewhere it can't be
    let document = document(&mut s);
    s.press(KEYS.export);
    s.cx.simulate_new_path_selection(|_| None);
    s.settle();
    assert!(s.with(|_, cx| document.read(cx).problem.as_ref().is_none_or(|p| !p.text.contains("salida"))));
    s.press(KEYS.export);
    s.cx.simulate_new_path_selection(|_| Some(to.path().join("no/salida.txt")));
    s.settle();
    assert!(s.with(|_, cx| document.read(cx).problem.as_ref().unwrap().text.contains("salida.txt")));
}

#[gpui_kit::test]
fn a_transcript_is_deleted_only_after_a_yes(cx: &mut TestAppContext) {
    let _turn = library();
    let sound = keep_with_sound("a", "Reunión", "el presupuesto sube.");
    keep("b", "Clase", "hola a todos.", 20);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let ask = |s: &mut Screen| {
        s.app(|this, window, cx| this.ask_to_delete(this.entries[0].clone(), window, cx));
        s.settle();
        assert!(s.asks());
    };
    ask(&mut s);
    s.click("cancel");
    assert!(!s.asks() && history::find("a").is_some() && sound.exists());
    ask(&mut s);
    s.click("delete");
    assert!(history::find("a").is_none() && !sound.exists());
    assert_eq!((s.titles(), s.shown()), (vec!["Clase".into()], None));
}

#[gpui_kit::test]
fn one_deleted_while_it_is_made_doesnt_come_back(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "En vivo", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let document = document(&mut s);
    let shared = s.with(|_, cx| document.read(cx).shared.clone());
    s.app(|this, window, cx| {
        document.update(cx, |d, _| d.phase = Phase::Running);
        this.running.push(document.clone());
        this.ask_to_delete(this.entries[0].clone(), window, cx);
    });
    s.settle();
    s.click("delete");
    // something more is heard, and then the app quits
    shared.edit(|t| t.done += 1.0);
    s.with(|_, cx| document.update(cx, |d, _| d.keep_at_once()));
    s.settle();
    assert!(history::find("a").is_none() && s.app(|this, _, _| this.running.is_empty()));
}

#[gpui_kit::test]
fn the_sound_can_be_moved_through(cx: &mut TestAppContext) {
    let _turn = library();
    keep_with_sound("a", "Reunión", "el presupuesto sube.");
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let document = document(&mut s);
    until(&mut s, "the sound is read", |s| s.with(|_, cx| document.read(cx).shared.read().loudness.duration() > 9.0));
    let position = |s: &mut Screen| s.with(|_, cx| document.read(cx).position);
    s.click("forward");
    assert_eq!(position(&mut s), 10.0);
    s.press("left");
    assert_eq!(position(&mut s), 5.0);
    s.click("back");
    assert_eq!(position(&mut s), 0.0); // not before the start
    s.click("pauses");
    assert!(s.with(|_, cx| settings::get(cx).skip_pauses));
    s.with(|_, cx| document.update(cx, |d, cx| d.set_speed(1.5, cx)));
    let speed = s.with(|_, cx| (settings::get(cx).speed, document.read(cx).player.as_ref().unwrap().speed()));
    assert_eq!(speed, (1.5, 1.5));
    // nothing of this changed what was kept
    assert!(history::find("a").unwrap().complete);
}

#[gpui_kit::test]
fn a_transcript_whose_sound_is_gone_is_still_read(cx: &mut TestAppContext) {
    let _turn = library();
    std::fs::remove_file(keep_with_sound("a", "Reunión", "el presupuesto sube.")).unwrap();
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let document = document(&mut s);
    let (problem, player, words) = s.with(|_, cx| {
        let d = document.read(cx);
        (d.problem.is_some(), d.player.is_some(), d.shared.read().segments[0].words.len())
    });
    assert_eq!((problem, player, words), (true, false, 3));
}

#[gpui_kit::test]
fn the_inspector_changes_how_it_looks(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    s.press(KEYS.inspector);
    s.click("view-tab");
    s.click_at(("columns", 2));
    s.click("larger");
    s.click("waveform");
    let now = s.with(|_, cx| (settings::get(cx).columns, settings::get(cx).text_size, settings::get(cx).waveform));
    assert_eq!(now, (2, 17.0, true));
    (0..8).for_each(|_| s.click("smaller"));
    assert_eq!(s.with(|_, cx| settings::get(cx).text_size), 12.0); // no smaller than can be read
    s.click("timeline");
    s.click("one-lane");
    assert!(s.with(|_, cx| settings::get(cx).one_lane));
    // and it's remembered
    assert!(settings::Settings::load().one_lane);
}

/// A transcript whose speakers are known by their voice: here, two that differ.
pub(super) fn keep_with_voices(id: &str) {
    keep(id, "Reunión", "hola qué tal todo bien", 10);
    let entry = history::find(id).unwrap();
    let mut contents = entry.load();
    let mut voices = Default::default();
    for (print, at) in [(vec![1.0, 0.0], 0.0), (vec![0.0, 1.0], 20.0)] {
        let words = (0..6).map(|i| Word::new("palabra", at + f64::from(i), at + f64::from(i) + 0.9)).collect();
        let mut one = Segment { start: at, end: at + 6.0, text: "palabra".into(), words, language: None };
        let phrases = transcriber_core::speakers::phrases(&one.words);
        let prints: Vec<_> = phrases.iter().map(|_| Some(print.clone())).collect();
        contents.speakers.label(&mut one, &phrases, &prints, &voices);
        if at == 0.0 {
            contents.segments.clear();
        }
        contents.segments.push(one);
    }
    contents.speakers.rename(0, "", &mut voices);
    history::save(entry, &contents).unwrap();
}

#[gpui_kit::test]
fn speakers_are_named_joined_and_set_apart(cx: &mut TestAppContext) {
    let _turn = library();
    keep_with_voices("a");
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    s.press(KEYS.inspector);
    let document = document(&mut s);
    let name =
        |s: &mut Screen, id: usize| s.with(|_, cx| crate::transcript::name(&document.read(cx).shared.read(), id));
    s.click_at(("person", 0));
    s.type_in("Ana");
    s.press("enter");
    assert_eq!(name(&mut s, 0), "Ana");
    assert_eq!(session::load_voices().people[0].name, "Ana"); // to know her next time

    s.click_at(("person", 0));
    s.click("same");
    s.click_at(("join", 1));
    let person = |s: &mut Screen, id: usize| s.with(|_, cx| document.read(cx).shared.read().speakers.person(id));
    assert_eq!(person(&mut s, 0), person(&mut s, 1));
    s.click("apart");
    assert_ne!(person(&mut s, 0), person(&mut s, 1));
}

#[gpui_kit::test]
fn a_translation_is_chosen_and_left(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Reunión", "el presupuesto sube.", 10);
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    let document = document(&mut s);
    // to the language it's in already: there's nothing to ask macOS for
    s.with(|_, cx| document.update(cx, |d, cx| d.set_translation(Some("es"), cx)));
    s.settle();
    let before = s.with(|_, cx| document.read(cx).translation.version);
    assert_eq!(s.with(|_, cx| settings::get(cx).translate_to.clone()).as_deref(), Some("es"));
    assert!(s.with(|_, cx| document.read(cx).translation.done.is_empty()));
    s.with(|_, cx| {
        document.update(cx, |d, cx| {
            d.translation.done.insert("el presupuesto sube.".into(), Some("the budget rises.".into()));
            d.set_translation(None, cx);
        });
    });
    s.settle();
    assert!(s.with(|_, cx| settings::get(cx).translate_to.is_none()));
    assert!(
        s.with(|_, cx| document.read(cx).translation.done.is_empty() && document.read(cx).translation.version > before)
    );
}

// ---- new ones

#[gpui_kit::test]
fn quitting_keeps_what_was_being_recorded(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let document = s.app(|_, _, cx| {
        let entry = Entry::for_live("En vivo".into(), Kind::App, "m");
        cx.new(|cx| Document::open(entry, cx))
    });
    s.with(|_, cx| {
        document.update(cx, |d, _| {
            d.phase = Phase::Running;
            d.shared.edit(|t| {
                (t.finished, t.audio) = (false, vec![0.1; 32_000]);
                let words = vec![Word::new("hola", 0.0, 1.0)];
                t.segments = vec![Segment { start: 0.0, end: 1.0, text: "hola".into(), words, language: None }];
            });
            d.keep_at_once();
        });
    });
    let kept = &history::list()[0];
    assert_eq!((kept.name.as_str(), kept.load().segments[0].text.as_str()), ("En vivo", "hola"));
    assert_eq!(std::fs::metadata(kept.audio.as_ref().unwrap()).unwrap().len(), 44 + 64_000);
}

#[gpui_kit::test]
fn files_open_what_was_done_and_ask_for_what_is_missing(cx: &mut TestAppContext) {
    let _turn = library();
    let home = tempfile::tempdir().unwrap();
    let (done, new) = (home.path().join("hecho.wav"), home.path().join("nuevo.wav"));
    silence(&done);
    session::write_wav(&new, &[0.1; 16_000]).unwrap();
    let mut s = Screen::open(cx, true);
    let entry = s.with(|_, cx| {
        let s = settings::get(cx);
        Entry::for_file(&done, &s.model().id, &s.options).unwrap()
    });
    let segments = vec![Segment {
        start: 0.0,
        end: 1.0,
        text: "ya".into(),
        words: vec![Word::new("ya", 0.0, 1.0)],
        language: None,
    }];
    history::save(Entry { complete: true, ..entry }, &Contents { segments, ..Default::default() }).unwrap();
    s.press(KEYS.open);
    s.cx.simulate_path_prompt_response(|_| Some(vec![done.clone()]));
    s.settle();
    assert_eq!(s.shown().as_deref(), Some("hecho"));
    assert!(!s.asks());
    // a file to be transcribed needs the model; a cancelled choice does nothing
    s.press(KEYS.open);
    s.cx.simulate_path_prompt_response(|_| None);
    s.settle();
    assert!(!s.asks());
    remove_models();
    s.press(KEYS.open);
    s.cx.simulate_path_prompt_response(|_| Some(vec![new]));
    s.settle();
    assert!(s.asks() && s.app(|this, _, _| this.running.is_empty()));
}

pub(super) fn remove_models() {
    for m in store().speech() {
        let _ = std::fs::remove_file(store().path(&m));
    }
}

#[gpui_kit::test]
fn doing_it_again_takes_nothing_away_without_a_model(cx: &mut TestAppContext) {
    let _turn = library();
    let sound = keep_with_sound("a", "Reunión", "el presupuesto sube.");
    remove_models();
    let mut s = Screen::open(cx, true);
    s.click_at(("entry", 0));
    s.press(KEYS.inspector);
    s.click("info-tab");
    s.click("again");
    assert!(s.asks());
    assert!(sound.exists() && history::find("a").unwrap().load().segments.len() == 1);
}

#[gpui_kit::test]
fn a_link_downloads_nothing_without_a_yes(cx: &mut TestAppContext) {
    let _turn = library();
    let site = Site::new();
    let mut s = Screen::open(cx, true);
    let url = format!("{}/uno.mp3", site.address);
    let ask = |s: &mut Screen| {
        let url = url.clone();
        s.app(|this, window, cx| this.confirm_address(url, None, window, cx));
        s.settle();
        assert!(s.asks());
    };
    ask(&mut s);
    s.click("cancel");
    assert!(!s.asks() && site.asked().is_empty() && s.app(|this, _, _| this.fetch.is_none()));
    ask(&mut s);
    remove_models();
    s.click("fetch");
    until(&mut s, "it's downloaded", |s| s.app(|this, _, _| this.fetch.is_none()));
    assert_eq!(site.asked(), ["/uno.mp3"]);
}

/// A web site on this Mac with a podcast, so that nothing outside is asked for.
struct Site {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Site {
    fn new() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(vec![]));
        let (seen, here) = (asked.clone(), address.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (mut request, mut buffer) = (vec![], [0; 1024]);
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buffer[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let Some(path) = request.split(' ').nth(1).map(str::to_owned) else { continue };
                let feed = format!(
                    "<rss><channel><title>Radio</title><item><title>Uno</title><enclosure url=\"{here}/uno.mp3\"/></item>\
                     <item><title>Dos</title><enclosure url=\"{here}/falta.mp3\"/></item></channel></rss>"
                );
                let (status, body) = match path.as_str() {
                    "/feed.xml" => ("200 OK", feed.into_bytes()),
                    "/uno.mp3" => ("200 OK", vec![1; 5000]),
                    _ => ("404 Not Found", vec![]),
                };
                seen.lock().unwrap().push(path);
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { address, asked }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

#[gpui_kit::test]
fn a_podcast_is_found_and_its_episode_fetched(cx: &mut TestAppContext) {
    let _turn = library();
    let site = Site::new();
    remove_models();
    let mut s = Screen::open(cx, true);
    let look = |s: &mut Screen| {
        s.app(|this, window, cx| this.find_podcast(window, cx));
        s.settle();
        s.type_in(&format!("{}/feed.xml", site.address));
        s.press("enter");
        until(s, "the episodes are listed", |s| s.with(|window, _| window.try_find(("episode", 1usize)).is_some()));
    };
    look(&mut s);
    s.click_at(("episode", 0));
    until(&mut s, "it's downloaded", |s| s.app(|this, _, _| this.fetch.is_none()));
    assert_eq!(site.asked(), ["/feed.xml", "/uno.mp3"]);
    // it's here, and next it needs the model
    assert!(s.asks() && s.app(|this, _, _| this.error.is_none()));
    s.press("escape");
    // one that isn't there says so
    look(&mut s);
    s.click_at(("episode", 1));
    until(&mut s, "it fails", |s| s.app(|this, _, _| this.fetch.is_none()));
    assert!(s.app(|this, _, _| this.error.is_some()));
}

// ---- the settings

#[gpui_kit::test]
fn the_users_voice_and_name_are_set(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let page = s.open_settings(Page::General);
    if !cfg!(target_os = "macos") {
        // only macOS says which app has the microphone open: there are no calls to be heard in, nor a name for them
        assert!(s.with(|window, _| window.try_find("my-voice").is_none()));
        return;
    }
    s.click("my-voice");
    assert!(!s.with(|_, cx| settings::get(cx).my_voice));
    s.click("my-voice");
    assert!(s.with(|_, cx| settings::get(cx).my_voice));
    let unnamed = s.with(|_, cx| settings::get(cx).names().user);
    assert!(["Yo", "Me"].contains(&unnamed.as_str())); // in either language
    let name = s.with(|_, cx| page.read(cx).my_name.clone());
    s.with(|window, cx| name.focus_handle(cx).focus(window, cx));
    s.type_in(" Ana ");
    assert_eq!(s.with(|_, cx| settings::get(cx).names().user), "Ana");
    assert_eq!(settings::Settings::load().my_name, "Ana");
}

/// As if it had been downloaded.
pub(super) fn place(id: &str) -> PathBuf {
    let model = store().find(id).unwrap();
    let path = store().path(&model);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(&path).unwrap().set_len(model.bytes).unwrap();
    path
}

#[gpui_kit::test]
fn a_model_is_used_and_deleted(cx: &mut TestAppContext) {
    let _turn = library();
    remove_models();
    let id = "parakeet-ultra/Q8_0";
    let path = place(id);
    let mut s = Screen::open(cx, true);
    s.open_settings(Page::Models);
    assert_eq!(s.with(|_, cx| settings::get(cx).model().id), DEFAULT);
    s.click_on(format!("use-{id}"));
    assert_eq!(s.with(|_, cx| settings::get(cx).model().id), id);
    s.click_on(format!("delete-{id}"));
    s.click("cancel");
    assert!(path.exists());
    s.click_on(format!("delete-{id}"));
    s.click("delete");
    assert!(!path.exists());
    s.with(|window, _| assert!(window.try_find(SharedString::from(format!("get-{id}"))).is_some()));
}

#[gpui_kit::test]
fn a_model_that_cant_be_told_the_language_changes_it(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let language = |s: &mut Screen| s.with(|_, cx| settings::get(cx).options.language.clone());
    let one = store().find(DEFAULT).unwrap();
    s.with(|_, cx| {
        settings::change(cx, |s| (s.options.language, s.options.clean) = (Some("es".into()), true));
        let only = |l: &[&str], detects| {
            let languages = l.iter().map(|l| (*l).to_owned()).collect();
            transcriber_engine::models::Model { languages, detects, clean: false, ..one.clone() }
        };
        crate::hub::use_model(&only(&["es", "en"], false), cx);
        assert_eq!(settings::get(cx).options.language.as_deref(), Some("es"));
        assert!(!settings::get(cx).options.clean); // it doesn't know how
        crate::hub::use_model(&only(&["fr", "en"], true), cx);
        assert_eq!(settings::get(cx).options.language, None); // it finds out by itself
        crate::hub::use_model(&only(&["fr", "en"], false), cx);
    });
    assert_eq!(language(&mut s).as_deref(), Some("en"));
}

#[gpui_kit::test]
fn the_models_folder_is_changed_and_changed_back(cx: &mut TestAppContext) {
    let _turn = library();
    remove_models();
    let path = place("parakeet-ultra/Q8_0");
    let other = tempfile::tempdir().unwrap();
    let mut s = Screen::open(cx, true);
    s.open_settings(Page::Models);
    let usual = store().folder();
    s.click("change-folder");
    s.cx.simulate_path_prompt_response(|_| Some(vec![other.path().to_owned()]));
    s.settle();
    assert_eq!(store().folder(), usual); // not before saying what to do with the models
    s.click("leave");
    until(&mut s, "the folder changes", |_| store().folder() == other.path());
    assert!(path.exists());
    s.settle();
    s.click("usual-folder");
    until(&mut s, "the folder is the usual one", |_| store().folder() == usual);
    std::fs::remove_file(path).unwrap();
}

#[gpui_kit::test]
fn a_voice_is_forgotten(cx: &mut TestAppContext) {
    let _turn = library();
    let voices = serde_json::json!({ "people": [
        { "name": "Ana", "prints": [{ "print": [1.0, 0.0], "n": 3 }] },
        { "name": "Luis", "prints": [{ "print": [0.0, 1.0], "n": 3 }] }
    ] });
    transcriber_engine::files::save("voices.json", &voices).unwrap();
    assert_eq!(session::load_voices().people.len(), 2);
    let mut s = Screen::open(cx, true);
    s.open_settings(Page::Voices);
    s.click_at(("forget", 0));
    let left: Vec<_> = session::load_voices().people.into_iter().map(|p| p.name).collect();
    assert_eq!(left, ["Luis"]);
}

// ---- programs, from the settings

impl Screen<'_> {
    /// The settings at the API's page, where the server will take this port; 0 for any that's free.
    fn open_api(&mut self, port: u16) {
        self.with(|_, cx| cx.set_global(Api { port, ..Default::default() }));
        self.open_settings(Page::Api);
    }

    /// Turns it on, and gives the port it has taken.
    fn let_in(&mut self) -> u16 {
        self.click("api");
        until(self, "programs are let in", |s| s.with(|_, cx| cx.global::<Api>().server.is_some()));
        self.with(|_, cx| cx.global::<Api>().server.as_ref().unwrap().port)
    }

    fn copy(&mut self, id: &'static str) -> String {
        self.click(id);
        self.cx.read_from_clipboard().and_then(|c| c.text()).unwrap()
    }
}

/// What a program with a key is told, if anything answers.
fn knock(address: &str, key: &str) -> Option<u16> {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let request = agent.get(address).header("Authorization", format!("Bearer {key}"));
    request.call().ok().map(|r| r.status().as_u16())
}

fn transcripts(port: u16) -> String {
    format!("http://127.0.0.1:{port}/v1/transcripts")
}

#[gpui_kit::test]
fn programs_get_in_only_while_they_are_let(cx: &mut TestAppContext) {
    let _turn = library();
    assert_eq!(Api::default().port, transcriber_api::PORT);
    let mut s = Screen::open(cx, true);
    s.open_api(0);
    assert!(s.with(|_, cx| !settings::get(cx).api && cx.global::<Api>().server.is_none()));
    s.with(|window, _| assert!(window.try_find("copy-key").is_none() && window.try_find("new-key").is_none()));

    let port = s.let_in();
    assert!(settings::Settings::load().api);
    let key = transcriber_api::key().unwrap();
    assert_eq!((knock(&transcripts(port), &key), knock(&transcripts(port), "no")), (Some(200), Some(401)));
    let log = s.with(|_, cx| cx.global::<Api>().server.as_ref().unwrap().log());
    assert_eq!(log.iter().map(|l| l.allowed).collect::<Vec<_>>(), [false, true]); // newest first

    s.click("api");
    until(&mut s, "programs are kept out", |_| knock(&transcripts(port), &key).is_none());
    assert!(!settings::Settings::load().api);
    s.with(|window, _| assert!(window.try_find("copy-key").is_none()));

    // and in again, at the same place
    s.with(|_, cx| cx.global_mut::<Api>().port = port);
    assert_eq!(s.let_in(), port);
    assert_eq!(knock(&transcripts(port), &key), Some(200));
}

#[gpui_kit::test]
fn a_renewed_key_shuts_out_the_old_one_at_once(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    s.open_api(0);
    let address = transcripts(s.let_in());
    let old = s.copy("copy-key");
    assert_eq!((old.as_str(), knock(&address, &old)), (transcriber_api::key().unwrap().as_str(), Some(200)));
    s.click("new-key");
    let new = s.copy("copy-key");
    assert_ne!(old, new);
    assert_eq!((knock(&address, &old), knock(&address, &new)), (Some(401), Some(200)));
    // it's the one kept, for when the app is opened again
    assert_eq!(std::fs::read_to_string(transcriber_api::key_file()).unwrap(), new);
}

#[gpui_kit::test]
fn what_is_copied_to_connect_works_as_it_is(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    s.open_api(0);
    let port = s.let_in();
    let key = transcriber_api::key().unwrap();

    let curl = s.copy("copy-curl");
    let parts: Vec<_> = curl.split('"').collect();
    assert_eq!((parts[0], parts[1]), ("curl -H ", format!("Authorization: Bearer {key}").as_str()));
    assert_eq!(knock(parts[3], &key), Some(200), "{curl}");

    let http: serde_json::Value = serde_json::from_str(&s.copy("copy-http")).unwrap();
    let server = &http["mcpServers"]["transcriber"];
    assert_eq!(server["url"], format!("http://127.0.0.1:{port}/mcp"));
    assert_eq!(server["headers"]["Authorization"], format!("Bearer {key}"));

    // the bundled program reads the key by itself: it isn't left around in others' files
    let code = s.copy("copy-code");
    let program = format!("{}transcriber-mcp{}", std::path::MAIN_SEPARATOR, std::env::consts::EXE_SUFFIX);
    assert!(
        code.starts_with("claude mcp add --scope user transcriber -- \"") && code.ends_with(&format!("{program}\""))
    );
    let desktop = s.copy("copy-desktop");
    let read: serde_json::Value = serde_json::from_str(&desktop).unwrap();
    assert!(read["mcpServers"]["transcriber"]["command"].as_str().unwrap().ends_with(&program), "{desktop}");
    assert!(!code.contains(&key) && !desktop.contains(&key));
}

#[gpui_kit::test]
fn if_the_port_is_taken_it_says_so_and_can_be_tried_again(cx: &mut TestAppContext) {
    let _turn = library();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut s = Screen::open(cx, true);
    s.open_api(other.local_addr().unwrap().port());
    s.click("api");
    until(&mut s, "it says why", |s| s.with(|_, cx| cx.global::<Api>().error.is_some()));
    assert!(s.with(|_, cx| cx.global::<Api>().server.is_none()));
    drop(other);
    s.click("api");
    s.let_in();
    assert!(s.with(|_, cx| cx.global::<Api>().error.is_none()));
}

#[gpui_kit::test]
fn a_recording_needs_the_model_first(cx: &mut TestAppContext) {
    let _turn = library();
    remove_models();
    let mut s = Screen::open(cx, true);
    s.app(|this, window, cx| this.start(Start::Live(Source::App), window, cx));
    s.settle();
    assert!(s.asks() && s.app(|this, _, _| this.running.is_empty()));
}
