//! Keeping the library in order: folders, and names taken from what was said.
use super::actions::{document, open, until};
use super::*;
use crate::naming::Naming;
use crate::ui::settings::Page;
use crate::ui::sidebar::{Row, about};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use transcriber_core::title::Failure;
use transcriber_engine::history::{Folder, Named};
use transcriber_translate::title::Status;

/// Enough said for it to be about something.
const TALK: &str = "quería ver contigo el presupuesto del trimestre porque marketing se ha pasado un doce por ciento y hay que \
    recortar la campaña de enero antes de la reunión con dirección del jueves";

impl Screen<'_> {
    /// The list as it's seen: folders with how many they have, days, and transcripts under them.
    fn library(&mut self) -> Vec<String> {
        self.app(|this, _, cx| {
            let row = |r: &Row| match r {
                Row::Folders => "CARPETAS".into(),
                Row::NewFolder => "…".into(),
                Row::Folder(i, n) => format!("[{}] {n}", this.folders[*i].name),
                Row::Group(_) => "--".into(),
                Row::Entry(i) => this.entries[*i].name.clone(),
            };
            this.rows(cx).iter().map(row).collect()
        })
    }

    fn folder(&mut self, name: &str) -> Folder {
        self.app(|this, _, _| this.folders.iter().find(|f| f.name == name).unwrap().clone())
    }

    fn make_folder(&mut self, name: &str) -> Folder {
        self.click("new-folder");
        self.type_in(name);
        self.press("enter");
        self.folder(name)
    }

    fn put(&mut self, id: &str, folder: Option<&Folder>) {
        let folder = folder.map(|f| f.id.clone());
        self.app(|this, _, cx| this.put(id, folder.as_deref(), cx));
        self.settle();
    }
}

fn three() {
    keep("a", "Reunión", "el presupuesto sube.", 10);
    keep("b", "Clase", "hola a todos.", 20);
    keep("c", "Médico", "todo bien.", 30);
}

pub fn transcripts_are_put_in_folders(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    assert_eq!(s.library(), ["CARPETAS", "--", "Reunión", "Clase", "Médico"]);
    let work = s.make_folder("Trabajo");
    s.make_folder("Ámbar");
    assert_eq!(s.library()[..3], ["CARPETAS", "[Ámbar] 0", "[Trabajo] 0"]);
    s.put("a", Some(&work));
    s.put("c", Some(&work));
    let open = ["CARPETAS", "[Ámbar] 0", "[Trabajo] 2", "Reunión", "Médico", "--", "Clase"];
    assert_eq!(s.library(), open);
    // it can be folded, and stays so
    s.click_at(("folder", 1));
    assert_eq!(s.library(), ["CARPETAS", "[Ámbar] 0", "[Trabajo] 2", "--", "Clase"]);
    assert_eq!(settings::Settings::load().folded, vec![work.id.clone()]);
    s.click_at(("folder", 1));
    assert_eq!(s.library(), open);
    // and what is in it is opened as any other
    s.click_at(("entry", 0));
    assert_eq!(s.shown().as_deref(), Some("Reunión"));
    s.put("a", None);
    assert_eq!(s.library(), ["CARPETAS", "[Ámbar] 0", "[Trabajo] 1", "Médico", "--", "Reunión", "Clase"]);
}

#[gpui_kit::test]
fn when_each_was_is_told_in_a_folder_too(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    s.put("a", Some(&work));
    let now = crate::when::now();
    for name in ["Reunión", "Clase"] {
        let entry = s.app(|this, _, _| this.entries.iter().find(|e| e.name == name).unwrap().clone());
        assert_eq!(entry.folder.is_some(), name == "Reunión");
        let length = crate::transcript::clock(entry.duration);
        assert_eq!(about(&entry, now), format!("{} · {length}", crate::when::short(entry.created_at, now)));
    }
    for row in 0..3usize {
        assert!(s.with(|window, _| window.try_find(("when", row)).is_some()), "{row}");
    }
}

#[gpui_kit::test]
fn a_transcript_is_dragged_in_and_out(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    let drag = |s: &mut Screen, from: (&'static str, usize), to: (&'static str, usize)| {
        s.with(|window, cx| window.drag_to(from, to, cx));
        s.settle();
    };
    drag(&mut s, ("entry", 1), ("folder", 0));
    assert_eq!(history::find("b").unwrap().folder, Some(work.id.clone()));
    // onto another that's in it, too
    drag(&mut s, ("entry", 0), ("entry", 1));
    assert_eq!(s.library(), ["CARPETAS", "[Trabajo] 2", "Reunión", "Clase", "--", "Médico"]);
    // and out, onto a day or onto one that has none
    drag(&mut s, ("entry", 0), ("day", 4));
    drag(&mut s, ("entry", 1), ("entry", 2));
    assert_eq!(s.library(), ["CARPETAS", "[Trabajo] 0", "--", "Reunión", "Clase", "Médico"]);
    assert_eq!(s.shown(), None); // dragging opens nothing
}

#[gpui_kit::test]
fn a_folder_is_renamed_and_deleted_without_what_it_has(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    s.make_folder("Acme");
    s.put("a", Some(&work));
    let rename = |s: &mut Screen, name: &str| {
        s.app(|this, window, cx| this.start_renaming_folder(&work, window, cx));
        s.settle();
        s.press("secondary-a");
        s.type_in(name);
        s.press("enter");
    };
    rename(&mut s, "Proyectos");
    assert_eq!(s.folder("Proyectos").id, work.id);
    // a name that's taken isn't given, and it says so
    rename(&mut s, "acme");
    assert!(s.app(|this, _, _| this.error.is_some()) && s.folder("Proyectos").id == work.id);

    let delete = |s: &mut Screen, name: &str| {
        let folder = s.folder(name);
        s.app(|this, window, cx| this.ask_to_delete_folder(folder, window, cx));
        s.settle();
    };
    delete(&mut s, "Acme"); // it has nothing: there's nothing to ask
    assert_eq!(s.library()[1], "[Proyectos] 1");
    delete(&mut s, "Proyectos");
    s.click("cancel");
    assert_eq!(s.library()[1], "[Proyectos] 1");
    delete(&mut s, "Proyectos");
    s.click("delete");
    assert_eq!(s.library(), ["CARPETAS", "--", "Reunión", "Clase", "Médico"]);
    assert_eq!(history::find("a").unwrap().load().segments.len(), 1);
}

#[gpui_kit::test]
fn a_folder_without_a_name_isnt_made(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    s.click("new-folder");
    assert_eq!(s.library()[..2], ["CARPETAS", "…"]);
    s.press("enter");
    assert!(s.app(|this, _, _| this.error.is_none()));
    s.click("new-folder");
    s.type_in("Trabajo");
    s.press("escape");
    assert_eq!((s.library()[1].as_str(), history::folders().len()), ("--", 0));
    // one made for a transcript takes it in
    s.app(|this, window, cx| this.new_folder(Some("b".into()), window, cx));
    s.settle();
    s.type_in("Trabajo");
    s.press("enter");
    assert_eq!(s.library()[..3], ["CARPETAS", "[Trabajo] 1", "Clase"]);
}

#[gpui_kit::test]
fn the_search_looks_in_every_folder(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    s.put("a", Some(&work));
    s.click_at(("folder", 0)); // even if it's folded
    s.press(KEYS.find);
    s.type_in("presupuesto");
    s.settle();
    assert_eq!(s.library(), ["--", "Reunión"]);
}

#[gpui_kit::test]
fn moving_one_that_is_open_lasts(cx: &mut TestAppContext) {
    let _turn = library();
    three();
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    s.click_at(("entry", 0));
    s.put("a", Some(&work));
    let document = document(&mut s);
    s.with(|_, cx| document.update(cx, |d, cx| d.rename("Presupuesto", cx)));
    until(&mut s, "it's kept", |_| history::find("a").unwrap().name == "Presupuesto");
    assert_eq!(history::find("a").unwrap().folder, Some(work.id));
}

#[gpui_kit::test]
fn a_big_library_is_listed_quickly(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let entry = |i: u64| Entry {
        id: format!("{i}"),
        name: format!("Llamada {i}"),
        created_at: crate::when::now() - i * 3600,
        folder: (!i.is_multiple_of(3)).then(|| format!("{}", i % 50)),
        ..Default::default()
    };
    s.app(|this, _, cx| {
        this.entries = (0..2000).map(entry).collect();
        this.folders = (0..50).map(|i| Folder { id: format!("{i}"), name: format!("Carpeta {i}") }).collect();
        let start = std::time::Instant::now();
        (0..20).for_each(|_| assert!(this.rows(cx).len() > 2000));
        // without optimisations: a small part of it, in the app
        assert!(start.elapsed() < Duration::from_millis(1000), "{:?}", start.elapsed());
    });
}

// ---- names

/// From here on, this is what the model says; gives how many times it's asked.
fn model(s: &mut Screen, status: Status, answer: Result<&'static str, &'static str>) -> Arc<AtomicUsize> {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let suggest = move |language: &str, text: &str| {
        assert!(language == "es" && text.contains("presupuesto"), "{language} {text}");
        count.fetch_add(1, SeqCst);
        answer.map(Into::into).map_err(|e| Failure::Other(e.into()))
    };
    s.with(|_, cx| cx.set_global(Naming { status: Arc::new(move |_| status), suggest: Arc::new(suggest) }));
    asked
}

/// A recording that has been under way and ends now: nothing is listened to.
fn record(s: &mut Screen, id: &str, text: &str) -> Entity<Document> {
    let entry = Entry { id: id.into(), ..Entry::for_live("Slack, 14:06".into(), Kind::App, "m") };
    let words = text.split(' ').enumerate().map(|(i, w)| Word::new(w, i as f64, i as f64 + 0.9)).collect();
    let segment = Segment { start: 0.0, end: 30.0, text: text.into(), words, language: Some("es".into()) };
    let document = s.app(|this, window, cx| {
        let document = cx.new(|cx| Document::open(entry, cx));
        document.update(cx, |d, _| {
            d.phase = crate::document::Phase::Running;
            d.shared.edit(|t| (t.finished, t.segments) = (false, vec![segment]));
        });
        this.watch(&document, window, cx);
        this.running.push(document.clone());
        this.show(Some(document.clone()), window, cx);
        document
    });
    s.settle();
    document
}

fn end(s: &mut Screen, document: &Entity<Document>) {
    let shared = s.with(|_, cx| document.read(cx).shared.clone());
    shared.edit(|t| t.finished = true);
    s.settle();
}

fn named(id: &str) -> (String, Named) {
    history::find(id).map(|e| (e.name, e.named)).unwrap()
}

const SLACK: &str = "Slack, 14:06";

pub fn a_call_is_named_when_it_ends(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let asked = model(&mut s, Status::Ready, Ok("\"Recorte de la campaña de enero.\""));
    let call = record(&mut s, "x", TALK);
    assert_eq!(asked.load(SeqCst), 0); // not before
    end(&mut s, &call);
    assert_eq!(s.shown().as_deref(), Some("Recorte de la campaña de enero"));
    until(&mut s, "it's kept", |_| named("x") == ("Recorte de la campaña de enero".into(), Named::Suggested));
    assert_eq!(asked.load(SeqCst), 1);
    s.settle();
    assert_eq!(s.titles(), ["Recorte de la campaña de enero"]);
    // and it can have the one it had
    s.app(|this, _, cx| this.take_back("x", cx));
    s.settle();
    assert_eq!((named("x"), s.shown().as_deref()), ((SLACK.into(), Named::App), Some(SLACK)));
}

#[gpui_kit::test]
fn one_the_user_named_is_left_alone(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let asked = model(&mut s, Status::Ready, Ok("Recorte de la campaña"));
    // before it ended
    let call = record(&mut s, "x", TALK);
    s.with(|_, cx| call.update(cx, |d, cx| d.rename("Lo mío", cx)));
    end(&mut s, &call);
    assert_eq!((named("x"), asked.load(SeqCst)), (("Lo mío".into(), Named::User), 0));

    // or is being named just then
    let call = record(&mut s, "y", TALK);
    s.click("title");
    end(&mut s, &call);
    assert_eq!(named("y").0, SLACK);
    s.press("escape");

    // or while the model was thinking
    let call = record(&mut s, "z", TALK);
    s.app(|this, _, cx| {
        this.suggest_name("z", Some(&call), false, cx);
        call.update(cx, |d, _| d.entry.rename("Lo otro"));
    });
    s.settle();
    assert_eq!(s.with(|_, cx| call.read(cx).entry.name.clone()), "Lo otro");
    // even if they had asked for one
    s.app(|this, _, cx| {
        this.suggest_name("z", Some(&call), true, cx);
        call.update(cx, |d, _| d.entry.rename("Lo último"));
    });
    s.settle();
    assert_eq!(s.with(|_, cx| call.read(cx).entry.name.clone()), "Lo último");
}

#[gpui_kit::test]
fn one_that_is_about_nothing_keeps_its_name(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    let asked = model(&mut s, Status::Ready, Ok("Saludo"));
    let call = record(&mut s, "a", "hola qué tal luego te llamo"); // it isn't even asked
    end(&mut s, &call);
    assert_eq!((named("a").0.as_str(), asked.load(SeqCst)), (SLACK, 0));
    for (id, answer) in [("b", Ok("Sin tema concreto")), ("c", Err("the model broke"))] {
        model(&mut s, Status::Ready, answer);
        let call = record(&mut s, id, TALK);
        end(&mut s, &call);
        assert_eq!(named(id), (SLACK.into(), Named::App), "{id}");
    }
    // and nobody is told about it: they didn't ask
    assert!(s.app(|this, _, _| this.error.is_none() && this.thinking.is_empty()));
}

#[gpui_kit::test]
fn names_arent_given_if_they_cant_be_or_arent_wanted(cx: &mut TestAppContext) {
    let _turn = library();
    let mut s = Screen::open(cx, true);
    for status in [Status::Off, Status::Downloading, Status::Unsupported, Status::Language] {
        let asked = model(&mut s, status, Ok("Recorte de la campaña"));
        let call = record(&mut s, "x", TALK);
        end(&mut s, &call);
        assert_eq!((named("x").0.as_str(), asked.load(SeqCst)), (SLACK, 0), "{status:?}");
        assert!(s.app(|this, _, _| this.error.is_none()));
        history::delete("x").unwrap();
    }
    let asked = model(&mut s, Status::Ready, Ok("Recorte de la campaña"));
    s.open_settings(Page::General);
    if !cfg!(target_os = "macos") {
        // names come from macOS's language model: elsewhere it's not offered
        assert!(s.with(|window, _| window.try_find("name-them").is_none()));
        return;
    }
    s.click("name-them");
    assert!(!settings::Settings::load().name_them);
    let call = {
        let main = s.app.clone();
        let window = s.cx.windows().into_iter().find(|w| *w != s.window).unwrap();
        s.window = window;
        assert_eq!(main, s.app);
        record(&mut s, "y", TALK)
    };
    end(&mut s, &call);
    assert_eq!((named("y").0.as_str(), asked.load(SeqCst)), (SLACK, 0));
}

#[gpui_kit::test]
fn one_deleted_meanwhile_doesnt_come_back(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", SLACK, TALK, 10);
    let mut s = Screen::open(cx, true);
    let home = transcriber_engine::files::folder();
    let suggest = move |_: &str, _: &str| {
        assert!(home.exists());
        history::delete("a").unwrap(); // as it thinks
        Ok("Recorte de la campaña de enero".into())
    };
    s.with(|_, cx| cx.set_global(Naming { status: Arc::new(|_| Status::Ready), suggest: Arc::new(suggest) }));
    s.app(|this, _, cx| this.suggest_name("a", None, true, cx));
    s.settle();
    assert!(history::find("a").is_none() && s.titles().is_empty());
}

#[gpui_kit::test]
fn a_name_is_asked_for_any_transcript(cx: &mut TestAppContext) {
    let _turn = library();
    keep("a", "Nota 3", TALK, 10);
    keep("b", "Clase", "hola a todos.", 20);
    history::rename("a", "Nota 4").unwrap();
    let mut s = Screen::open(cx, true);
    let ask = |s: &mut Screen, id: &str| {
        s.app(|this, _, cx| this.suggest_name(id, None, true, cx));
        s.settle();
    };
    let why = |s: &mut Screen| s.app(|this, _, _| this.error.take().map(|e| e.to_string()));
    for opened in [false, true] {
        if opened {
            open(&mut s, "a");
        }
        model(&mut s, Status::Ready, Ok("Presupuesto del trimestre"));
        ask(&mut s, "a"); // even if it's the user's: they asked
        until(&mut s, "it's kept", |_| named("a").0 == "Presupuesto del trimestre");
        assert_eq!(s.titles()[0], "Presupuesto del trimestre");
        s.app(|this, _, cx| this.take_back("a", cx));
        s.settle();
        assert_eq!(named("a"), ("Nota 4".into(), Named::User), "open: {opened}");
    }
    // if there's none, it says why
    assert_eq!(why(&mut s), None);
    ask(&mut s, "b");
    assert!(why(&mut s).is_some());
    for status in [Status::Off, Status::Downloading, Status::Unsupported, Status::Language] {
        model(&mut s, status, Ok("x"));
        ask(&mut s, "a");
        assert!(why(&mut s).is_some(), "{status:?}");
    }
    model(&mut s, Status::Ready, Err("the model broke"));
    ask(&mut s, "a");
    assert!(why(&mut s).unwrap().contains("the model broke"));
    assert_eq!(named("a").0, "Nota 4");
}

#[gpui_kit::test]
fn done_again_with_another_model_keeps_its_place_and_name(cx: &mut TestAppContext) {
    let _turn = library();
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("a.wav");
    super::actions::silence(&path);
    keep("a", "Reunión", TALK, 10);
    let entry = history::find("a").unwrap();
    let contents = entry.load();
    history::save(Entry { audio: Some(path), ..entry }, &contents).unwrap();
    for id in [transcriber_engine::models::DEFAULT, transcriber_engine::models::VOICE] {
        super::actions::place(id);
    }
    let mut s = Screen::open(cx, true);
    let work = s.make_folder("Trabajo");
    let stale = history::find("a").unwrap();
    s.put("a", Some(&work));
    history::change("a", |e| e.suggest("Presupuesto")).unwrap();
    s.app(|this, window, cx| {
        let entry = Entry { folder: stale.folder, ..history::find("a").unwrap() };
        this.start(crate::workspace::Start::Again(entry), window, cx);
        let new = this.running[0].read(cx).entry.clone();
        assert_ne!(new.id, "a");
        assert_eq!((new.name.as_str(), new.named, new.folder), ("Presupuesto", Named::Suggested, Some(work.id)));
        assert!(new.before.is_some());
    });
}
