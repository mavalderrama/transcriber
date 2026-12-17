//! The whole server, with a stand-in for the app.
use serde_json::{Value, json};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use transcriber_audio::tab::{Refusal, TabCapture};
use transcriber_core::types::{Segment, Word};
use transcriber_engine::session::Shared;
use transcriber_web::{Live, LiveState, Server};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

type Page = WebSocket<MaybeTlsStream<TcpStream>>;

fn server() -> (Server, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    (Server::start_on(listener, "es").unwrap(), host)
}

fn connect(host: &str, origin: Option<&str>) -> Result<Page, tungstenite::Error> {
    let mut request = format!("ws://{host}/socket").into_client_request().unwrap();
    if let Some(origin) = origin {
        request.headers_mut().insert("origin", origin.parse().unwrap());
    }
    request.headers_mut().insert("user-agent", "Mozilla/5.0 Chrome/159.0.0.0 Safari/537.36".parse().unwrap());
    let ws = tungstenite::connect(request)?.0;
    if let MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    Ok(ws)
}

fn page(host: &str) -> Page {
    connect(host, Some(&format!("http://{host}"))).unwrap()
}

fn tell(ws: &mut Page, what: Value) {
    ws.send(Message::text(what.to_string())).unwrap();
}

/// The next message that says something of `key`.
fn until(ws: &mut Page, key: &str) -> Value {
    for _ in 0..200 {
        if let Message::Text(text) = ws.read().unwrap() {
            let said: Value = serde_json::from_str(&text).unwrap();
            if said.get(key).is_some() {
                return said;
            }
        }
    }
    panic!("nothing about {key}");
}

fn ticket(server: &Server) -> String {
    server.invite().unwrap().split_once('#').unwrap().1.into()
}

/// A page that has been let in, and its session.
fn inside(server: &Server, host: &str) -> (Page, String) {
    let mut ws = page(host);
    tell(&mut ws, json!({ "ticket": ticket(server) }));
    let key = until(&mut ws, "session")["session"].as_str().unwrap().to_owned();
    (ws, key)
}

/// The app says yes to the next tab.
fn accept(server: &Server) -> (Arc<Live>, TabCapture, std::sync::mpsc::Receiver<Vec<f32>>) {
    let tab = server.tabs.recv_timeout(Duration::from_secs(5)).unwrap();
    let state = LiveState { running: true, title: "Pestaña".into(), ..Default::default() };
    let live = Live::new(Arc::new(Shared::default()), |_, s| format!("Hablante {}", s + 1), state);
    let (request, page) = tab.split();
    page.show(live.clone());
    let (capture, audio) = request.accept();
    (live, capture, audio)
}

fn said(text: &str, from: f64, speaker: usize) -> Segment {
    let word = |(i, w)| Word { speaker: Some(speaker), ..Word::new(w, from + i as f64, from + i as f64 + 0.9) };
    let words: Vec<Word> = text.split(' ').enumerate().map(word).collect();
    Segment { start: from, end: from + words.len() as f64, text: text.into(), words, language: None }
}

#[test]
fn the_page_comes_whole_and_closed_to_others() {
    let (_server, host) = server();
    for (path, kind) in
        [("", "text/html"), ("page.js", "text/javascript"), ("page.css", "text/css"), ("worklet.js", "text/javascript")]
    {
        let answer = ureq::get(format!("http://{host}/{path}")).call().unwrap();
        let get = |name: &str| answer.headers().get(name).unwrap().to_str().unwrap().to_owned();
        assert!(get("content-type").starts_with(kind), "{path}");
        let policy = get("content-security-policy");
        assert!(policy.contains("default-src 'none'") && policy.contains("frame-ancestors 'none'"));
        assert!(!policy.contains("unsafe"));
        assert_eq!(get("cache-control"), "no-store");
    }
    let status = |r: Result<_, ureq::Error>| match r {
        Err(ureq::Error::StatusCode(n)) => n,
        _ => 200,
    };
    assert_eq!(status(ureq::get(format!("http://{host}/../Cargo.toml")).call().map(drop)), 404);
    assert_eq!(status(ureq::post(format!("http://{host}/")).send_empty().map(drop)), 405);
    // by another name, or from another page
    assert_eq!(status(ureq::get(format!("http://{host}/")).header("host", "evil.example").call().map(drop)), 403);
    let port = host.split_once(':').unwrap().1;
    assert_eq!(status(ureq::get(format!("http://localhost:{port}/")).call().map(drop)), 403);
    assert_eq!(
        status(ureq::get(format!("http://{host}/")).header("origin", "https://evil.example").call().map(drop)),
        403
    );
}

/// The same page and extension serve both: they don't say which system they're on.
#[test]
fn what_the_browser_shows_is_true_on_any_system() {
    for text in [
        include_str!("../assets/page.js"),
        include_str!("../../../extension/_locales/es/messages.json"),
        include_str!("../../../extension/_locales/en/messages.json"),
    ] {
        assert!(!text.contains("esta Mac") && !text.contains("this Mac"), "{text}");
    }
}

#[test]
fn only_the_page_itself_reaches_the_socket() {
    let (_server, host) = server();
    let extension = transcriber_audio::tab::ORIGIN;
    for origin in [None, Some("https://evil.example"), Some("null"), Some("http://127.0.0.1:1"), Some(extension)] {
        assert!(connect(&host, origin).is_err(), "{origin:?}");
    }
}

#[test]
fn a_ticket_works_once_and_for_a_while() {
    let (server, host) = server();
    let refused = |hello: Value| {
        let mut ws = page(&host);
        tell(&mut ws, hello);
        until(&mut ws, "refused")["refused"].clone()
    };
    assert_eq!(refused(json!({ "ticket": "0".repeat(32) })), "expired");
    assert_eq!(refused(json!({ "session": "0".repeat(32) })), "expired");
    assert_eq!(refused(json!({ "hola": 1 })), "expired");
    let used = ticket(&server);
    let mut ws = page(&host);
    tell(&mut ws, json!({ "ticket": used }));
    let session = until(&mut ws, "session")["session"].clone();
    assert_eq!(refused(json!({ "ticket": used })), "expired");
    assert_eq!(refused(json!({ "ticket": session })), "expired"); // one can't be used as the other
    let late = ticket(&server);
    server.expire_tickets();
    assert_eq!(refused(json!({ "ticket": late })), "expired");
    // the same page again, such as after reloading it
    let mut again = page(&host);
    tell(&mut again, json!({ "session": session }));
    assert_eq!(until(&mut again, "session")["session"], session);
}

#[test]
fn a_tab_is_heard_and_its_words_shown() {
    let (server, host) = server();
    server.set_look(json!({ "dark": true }));
    let (mut ws, key) = inside(&server, &host);
    assert_eq!(until(&mut ws, "look")["look"]["dark"], true);
    tell(&mut ws, json!({ "start": { "rate": 48000 } }));
    let (live, capture, audio) = accept(&server);
    assert_eq!(until(&mut ws, "sharing")["sharing"], true);
    assert_eq!(until(&mut ws, "state")["state"]["title"], "Pestaña");

    ws.send(Message::binary((0..48_000).flat_map(|_| 0.5f32.to_le_bytes()).collect::<Vec<u8>>())).unwrap();
    let heard = audio.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!((15_900..=16_000).contains(&heard.len()) && (heard[8000] - 0.5).abs() < 0.01);
    live.shared.edit(|t| t.loudness = transcriber_core::loudness::Loudness::of(&heard));
    let level = until(&mut ws, "level");
    assert!(level["time"].as_f64().unwrap() > 0.9 && level["level"].as_f64().unwrap() > 0.0);

    live.set(LiveState { running: true, title: "Pestaña".into(), voice: Some(true), ..Default::default() });
    assert_eq!(until(&mut ws, "state")["state"]["voice"], true);
    assert!(!live.take_mute());
    tell(&mut ws, json!({ "mute": {} }));
    std::thread::sleep(Duration::from_millis(200));
    assert!(live.take_mute() && !live.take_mute());
    live.shared.edit(|t| (t.segments, t.pending) = (vec![said("Hola a todos.", 0.0, 0)], vec![said("y bue", 4.0, 1)]));
    let words = until(&mut ws, "words")["words"].clone();
    assert_eq!((&words["from"], &words["paragraphs"][0]["text"]), (&json!(0), &json!("Hola a todos.")));
    assert_eq!(words["paragraphs"][0]["speaker"], json!([0, "Hablante 1"]));
    assert_eq!(words["paragraphs"][1]["pending"], true);
    // only what is new
    live.shared.edit(|t| {
        t.segments.push(said("Y buenos días.", 4.0, 1));
        t.pending.clear();
    });
    let words = until(&mut ws, "words")["words"].clone();
    assert_eq!((&words["from"], words["paragraphs"].as_array().unwrap().len()), (&json!(1), 1));

    // stopped in the app: the page is told, so that it stops sharing
    drop(capture);
    assert_eq!(until(&mut ws, "sharing")["sharing"], false);
    // a page that comes back finds what it had
    drop(ws);
    let mut again = page(&host);
    tell(&mut again, json!({ "session": key }));
    assert_eq!(until(&mut again, "words")["words"]["paragraphs"].as_array().unwrap().len(), 2);
}

#[test]
fn the_sound_ends_when_the_page_says_so_or_goes() {
    let (server, host) = server();
    let (mut ws, _) = inside(&server, &host);
    for goes in [false, true] {
        tell(&mut ws, json!({ "start": { "rate": 16000 } }));
        let (_live, _capture, audio) = accept(&server);
        assert_eq!(until(&mut ws, "sharing")["sharing"], true);
        if goes {
            ws.close(None).unwrap()
        } else {
            tell(&mut ws, json!({ "stop": {} }))
        }
        let ended = audio.recv_timeout(Duration::from_secs(5));
        assert_eq!(ended, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    }
}

#[test]
fn the_app_can_say_no() {
    let (server, host) = server();
    let (mut ws, _) = inside(&server, &host);
    for (why, said) in [(Refusal::Busy, "busy"), (Refusal::Models, "models")] {
        tell(&mut ws, json!({ "start": { "rate": 48000 } }));
        server.tabs.recv_timeout(Duration::from_secs(5)).unwrap().request.refuse(why);
        let no = until(&mut ws, "sharing");
        assert_eq!((&no["sharing"], &no["why"]), (&json!(false), &json!(said)));
    }
}

#[test]
fn a_session_sees_only_its_own_and_can_be_closed() {
    let (server, host) = server();
    let (mut mine, _) = inside(&server, &host);
    let (mut other, key) = inside(&server, &host);
    tell(&mut mine, json!({ "start": { "rate": 48000 } }));
    let (live, ..) = accept(&server);
    live.shared.edit(|t| t.segments = vec![said("Es un secreto.", 0.0, 0)]);
    until(&mut mine, "words");
    let MaybeTlsStream::Plain(s) = other.get_ref() else { panic!() };
    s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    while let Ok(m) = other.read() {
        let said = m.to_string();
        assert!(!said.contains("secreto") && !said.contains("Pestaña"), "{said}");
    }
    let all = server.sessions();
    assert_eq!((all.len(), all[1].browser.as_str(), all[0].connected), (2, "Chrome", true));
    server.close(all[0].id);
    assert_eq!(until(&mut mine, "refused")["refused"], "closed");
    assert_eq!(server.sessions().len(), 1);
    // and with the server, all of them
    drop(server);
    std::thread::sleep(Duration::from_millis(200));
    let back = connect(&host, Some(&format!("http://{host}")));
    assert!(back.is_err(), "{key} still gets in");
}
