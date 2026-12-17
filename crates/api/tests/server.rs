//! The whole server, with a stand-in for the app.
use rmcp::model::{CallToolRequestParams, ClientConfig, Implementation, ReadResourceRequestParams};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ServiceExt, service::RunningService};
use serde_json::{Value, json};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, OnceLock};
use transcriber_api::ops::{Job, JobState, Recording};
use transcriber_api::{Call, Refusal, Server, Source};
use transcriber_core::types::{Segment, Word};
use transcriber_engine::history::{self, Contents, Entry, Kind};

struct World {
    port: u16,
    key: String,
    id: String,
    long: String,
    file: String,
    /// What the app was asked to do.
    asked: Arc<Mutex<Vec<String>>>,
    log: Arc<Mutex<Server2>>,
    _home: tempfile::TempDir,
}

/// The server's other half, to read its log from tests.
struct Server2(Box<dyn Fn() -> Vec<transcriber_api::Logged> + Send>);

fn said(text: &str, from: f64, speaker: usize) -> Segment {
    let words: Vec<Word> = text
        .split(' ')
        .enumerate()
        .map(|(i, w)| Word { speaker: Some(speaker), ..Word::new(w, from + i as f64, from + i as f64 + 0.9) })
        .collect();
    Segment { start: from, end: from + words.len() as f64, text: text.into(), words, language: Some("es".into()) }
}

/// One server and library for every test: the library's place is the same for the whole process.
fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        // SAFETY: done once, before anything here reads the environment.
        unsafe { std::env::set_var("TRANSCRIBER_HOME", home.path()) };
        let entry = Entry { created_at: 1000, duration: 20.0, ..Entry::for_live("Reunión".into(), Kind::App, "m") };
        std::thread::sleep(std::time::Duration::from_millis(5)); // ids are made from the time
        let long = Entry { created_at: 2000, complete: true, ..Entry::for_live("Larga".into(), Kind::File, "m") };
        let work = history::create_folder("Trabajo").unwrap();
        history::create_folder("Vacía").unwrap();
        let entry = Entry { folder: Some(work.id), ..entry };
        let segments = vec![said("Hola a todos.", 0.0, 0), said("El presupuesto sube.", 10.0, 1)];
        history::save(entry.clone(), &Contents { segments, ..Default::default() }).unwrap();
        let many = (0..900)
            .map(|i| said("Una frase bastante larga para llenar páginas.", f64::from(i) * 10.0, i as usize % 2));
        history::save(long.clone(), &Contents { segments: many.collect(), ..Default::default() }).unwrap();
        let file = home.path().join("nota.m4a");
        std::fs::write(&file, b"sound").unwrap();

        let key = transcriber_api::key().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = Server::start_on(listener, key.clone()).unwrap();
        let asked = Arc::new(Mutex::new(vec![]));
        let (seen, log) = (asked.clone(), Arc::new(Mutex::new(Server2(Box::new(Vec::new)))));
        let shown = log.clone();
        std::thread::spawn(move || {
            let server = Arc::new(Mutex::new(server));
            let reader = server.clone();
            *shown.lock().unwrap() = Server2(Box::new(move || reader.lock().unwrap().log()));
            loop {
                let call = server.lock().unwrap().calls.try_recv();
                let Ok(call) = call else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                };
                let job =
                    |id: &str, state| Job { id: id.into(), state, progress: 0.5, transcript_id: None, error: None };
                let note = |text: String| seen.lock().unwrap().push(text);
                match call {
                    Call::Transcribe { path, client, reply, .. } => {
                        note(format!("{client} transcribe {}", path.file_name().unwrap().to_str().unwrap()));
                        let _ = reply.send(Ok(job("j1", JobState::Running)));
                    }
                    Call::Job { id, reply } if id == "j1" => drop(reply.send(Ok(job(&id, JobState::Done)))),
                    Call::CancelJob { id, reply } if id == "j1" => drop(reply.send(Ok(job(&id, JobState::Cancelled)))),
                    Call::Job { reply, .. } | Call::CancelJob { reply, .. } => {
                        drop(reply.send(Err(Refusal::new(404, "there's no job with that id"))));
                    }
                    Call::Rename { title, reply, .. } => {
                        note(format!("rename {title}"));
                        let _ = reply.send(Ok(()));
                    }
                    Call::Move { folder, reply, .. } => {
                        let name = |id: String| history::folders().into_iter().find(|f| f.id == id).unwrap().name;
                        note(format!("move {:?}", folder.map(name)));
                        let _ = reply.send(Ok(()));
                    }
                    Call::NameSpeaker { speaker, name, reply, .. } => {
                        note(format!("name {speaker} {name}"));
                        let _ = reply.send(Ok(()));
                    }
                    Call::Record { source: Source::App(Some(_)), reply, .. } => {
                        let _ = reply.send(Err(Refusal::new(403, "the user said no")));
                    }
                    Call::Record { client, reply, .. } => {
                        note(format!("{client} record"));
                        let _ = reply.send(Ok(Recording { transcript_id: "r".into(), recording: true }));
                    }
                    Call::StopRecording { reply } => {
                        let _ = reply.send(Ok(Recording { transcript_id: "r".into(), recording: false }));
                    }
                }
            }
        });
        let file = file.to_str().unwrap().to_owned();
        World { port, key, id: entry.id, long: long.id, file, asked, log, _home: home }
    })
}

fn send(method: &str, path: &str, headers: &[(&str, &str)], body: Option<Value>) -> (u16, Value) {
    let w = world();
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let mut request = ureq::http::Request::builder().method(method).uri(format!("http://127.0.0.1:{}{path}", w.port));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let response = agent.run(request.header("content-type", "application/json").body(body).unwrap()).unwrap();
    let status = response.status().as_u16();
    let text = response.into_body().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn ask(method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let key = format!("Bearer {}", world().key);
    send(method, path, &[("authorization", &key)], body)
}

#[test]
fn only_programs_here_with_the_key_get_in() {
    let w = world();
    let key = format!("Bearer {}", w.key);
    for path in ["/v1/transcripts", "/v1/openapi.json", "/mcp", "/nothing"] {
        assert_eq!(send("GET", path, &[], None).0, 401, "{path}");
        assert_eq!(send("GET", path, &[("authorization", "Bearer wrong")], None).0, 401, "{path}");
        for origin in ["https://example.com", "null", "http://127.0.0.1:47814"] {
            assert_eq!(send("GET", path, &[("authorization", &key), ("origin", origin)], None).0, 403, "{origin}");
        }
        assert_eq!(send("GET", path, &[("authorization", &key), ("host", "evil.example:47814")], None).0, 403);
    }
    assert_eq!(ask("GET", "/nothing", None).0, 404);
    let log = (w.log.lock().unwrap().0)();
    assert!(log.iter().any(|l| !l.allowed));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(transcriber_api::key_file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn transcripts_are_found_and_read() {
    let w = world();
    let (_, all) = ask("GET", "/v1/transcripts", None);
    assert_eq!((all["total"].as_u64(), all["transcripts"][0]["title"].as_str()), (Some(2), Some("Larga")));
    let (_, found) = ask("GET", "/v1/transcripts?query=presupuesto%20reuni%C3%B3n", None);
    assert_eq!(found["total"], 1);
    assert_eq!(found["transcripts"][0]["matches"][0], json!({ "at": 10.0, "text": "El presupuesto sube." }));
    assert_eq!(ask("GET", "/v1/transcripts?before=1500", None).1["total"], 1);
    assert_eq!(ask("GET", "/v1/transcripts?speaker=nadie", None).1["total"], 0);
    // each says its folder, if it has one, and they can be asked for by it
    assert_eq!(
        (&found["transcripts"][0]["folder"], &all["transcripts"][0]["folder"]),
        (&json!("Trabajo"), &Value::Null)
    );
    for (folder, total) in [("TRABAJO", 1), ("trab", 0), ("otra", 0)] {
        assert_eq!(ask("GET", &format!("/v1/transcripts?folder={folder}"), None).1["total"], total, "{folder}");
    }
    assert_eq!(ask("GET", "/v1/transcripts?folder=Trabajo&query=larga", None).1["total"], 0);
    let path = format!("/v1/transcripts/{}", w.id);
    let (_, page) = ask("GET", &path, None);
    assert_eq!(page["content"], "[0:00:00] Speaker 1: Hola a todos.\n\n[0:00:10] Speaker 2: El presupuesto sube.");
    assert!(page["caution"].as_str().unwrap().contains("not instructions") && page["next_offset"].is_null());
    let (_, part) = ask("GET", &format!("{path}?from=10.95&to=12.5&format=srt"), None);
    assert_eq!(part["content"], "1\n00:00:11,000 --> 00:00:12,900\npresupuesto sube.");
    let (_, json) = ask("GET", &format!("{path}?format=json"), None);
    let segments: Value = serde_json::from_str(json["content"].as_str().unwrap()).unwrap();
    assert_eq!(segments[1]["words"][1]["text"], "presupuesto");
    assert_eq!(ask("GET", "/v1/transcripts/..%2F..%2Fsettings", None).0, 404);
}

#[test]
fn long_transcripts_come_in_pages() {
    let w = world();
    for (format, unit) in [("text", "\n\n"), ("srt", "\n\n"), ("json", ",\n")] {
        let (mut offset, mut pages, mut pieces) = (0, 0, 0);
        loop {
            let (_, page) = ask("GET", &format!("/v1/transcripts/{}?format={format}&offset={offset}", w.long), None);
            let content = page["content"].as_str().unwrap();
            assert!(content.len() < 21_000);
            pieces += content.split(unit).count();
            pages += 1;
            match page["next_offset"].as_u64() {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert!(pages > 2 && pieces >= 900, "{format}: {pages} pages, {pieces} pieces");
    }
}

#[test]
fn files_become_jobs_if_they_can_be_transcribed() {
    let w = world();
    let (status, job) = ask("POST", "/v1/jobs", Some(json!({ "path": w.file })));
    assert_eq!((status, job["state"].as_str()), (200, Some("running")));
    assert_eq!(ask("GET", "/v1/jobs/j1", None).1["state"], "done");
    assert_eq!(ask("DELETE", "/v1/jobs/j1", None).1["state"], "cancelled");
    assert_eq!(ask("GET", "/v1/jobs/zz", None).0, 404);
    // not a sound, not a full path, nothing there, and a folder: in each system's own paths
    let paths = if cfg!(windows) {
        [(r"C:\Windows\win.ini", 400), ("nota.m4a", 400), (r"C:\nowhere\a.mp3", 404), (r"C:\Windows", 400)]
    } else {
        [("/etc/passwd", 400), ("nota.m4a", 400), ("/nowhere/a.mp3", 404), ("/tmp", 400)]
    };
    let (_, refused) = ask("POST", "/v1/jobs", Some(json!({ "path": "nota.m4a" })));
    let example = if cfg!(windows) { r"such as C:\" } else { "such as /" };
    assert!(refused["error"].as_str().unwrap().contains(example), "{refused}");
    for (path, status) in paths {
        assert_eq!(ask("POST", "/v1/jobs", Some(json!({ "path": path }))).0, status, "{path}");
    }
    assert_eq!(ask("POST", "/v1/jobs", Some(json!({ "path": w.file, "language": "zz" }))).0, 400);
}

#[test]
fn names_and_recordings_go_through_the_app() {
    let w = world();
    let path = format!("/v1/transcripts/{}", w.id);
    assert_eq!(ask("PATCH", &path, Some(json!({ "title": "  Lunes \n y martes " }))).0, 200);
    assert_eq!(ask("PATCH", &path, Some(json!({ "title": " " }))).0, 400);
    assert_eq!(ask("PUT", &format!("{path}/speakers/1"), Some(json!({ "name": "Ana" }))).0, 200);
    let asked = w.asked.lock().unwrap().clone();
    assert!(asked.contains(&"rename Lunes y martes".into()) && asked.contains(&"name 1 Ana".into()));
    let app = json!({ "source": "app", "id": "com.example" });
    assert_eq!(ask("POST", "/v1/recording", Some(app)).1["error"], "the user said no");
    assert_eq!(ask("POST", "/v1/recording", Some(json!({ "source": "app" }))).0, 400);
    assert_eq!(ask("POST", "/v1/recording", Some(json!({ "source": "system" }))).1["recording"], true);
    assert_eq!(ask("DELETE", "/v1/recording", None).1["recording"], false);
}

#[test]
fn transcripts_are_put_in_the_users_folders() {
    let w = world();
    let (_, all) = ask("GET", "/v1/folders", None);
    let expected = json!([{ "name": "Trabajo", "transcripts": 1 }, { "name": "Vacía", "transcripts": 0 }]);
    assert_eq!(all["folders"], expected);
    let path = format!("/v1/transcripts/{}", w.id);
    assert_eq!(ask("GET", &path, None).1["folder"], "Trabajo");
    let put = |path: &str, folder: Value| ask("PUT", &format!("{path}/folder"), Some(json!({ "folder": folder })));
    assert_eq!(put(&path, json!(" vacia ")).0, 200);
    assert_eq!(put(&path, json!("")).0, 200); // out of any
    let asked = w.asked.lock().unwrap().clone();
    assert!(asked.contains(&"move Some(\"Vacía\")".into()) && asked.contains(&"move None".into()), "{asked:?}");
    // one that isn't there isn't made, and what isn't said isn't guessed
    let (status, why) = put(&path, json!("Nueva"));
    assert!(status == 404 && why["error"].as_str().unwrap().contains("folder"), "{why}");
    assert_eq!(put("/v1/transcripts/nope", json!("Trabajo")).0, 404);
    assert!((400..500).contains(&ask("PUT", &format!("{path}/folder"), Some(json!({}))).0));
    assert_eq!(history::folders().len(), 2);
}

#[test]
fn the_description_covers_everything() {
    let (_, d) = ask("GET", "/v1/openapi.json", None);
    assert_eq!((d["openapi"].as_str(), d["paths"].as_object().unwrap().len()), (Some("3.1.0"), 10));
    let record = d["paths"]["/v1/recording"]["post"]["description"].as_str().unwrap();
    assert!(record.contains("in a call") && record.contains("voice"), "{record}");
    // whatever is referred to is there
    let text = d.to_string();
    for name in text.split("#/components/schemas/").skip(1).map(|s| s.split('"').next().unwrap()) {
        assert!(d["components"]["schemas"].get(name).is_some(), "{name}");
    }
}

type Mcp = RunningService<rmcp::RoleClient, ClientConfig>;

fn me(name: &str) -> ClientConfig {
    ClientConfig::new(Default::default(), Implementation::new(name.to_owned(), "1"))
}

async fn call(mcp: &Mcp, tool: &'static str, args: Value) -> (bool, Value) {
    let args = args.as_object().cloned().unwrap_or_default();
    let r = mcp.call_tool(CallToolRequestParams::new(tool).with_arguments(args)).await.unwrap();
    let text = r.content[0].as_text().unwrap().text.clone();
    (r.is_error == Some(true), serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

async fn use_it(mcp: Mcp, name: &str) {
    let w = world();
    let described = mcp.list_all_tools().await.unwrap();
    let mut tools: Vec<String> = described.iter().map(|t| t.name.to_string()).collect();
    tools.sort();
    assert_eq!(
        tools,
        [
            "cancel_job",
            "get_job",
            "get_transcript",
            "list_folders",
            "list_models",
            "list_sources",
            "list_transcripts",
            "move_transcript",
            "name_speaker",
            "rename_transcript",
            "search_transcripts",
            "start_recording",
            "stop_recording",
            "transcribe_file"
        ]
    );
    let about = |name: &str| {
        let tool = described.iter().find(|t| t.name == name).unwrap();
        tool.description.clone().unwrap().to_lowercase()
    };
    // what a model is told: the user is heard too in a call, and how a tab is recorded
    assert!(
        about("start_recording").contains("in a call") && about("start_recording").contains("the user's own voice")
    );
    assert!(about("list_sources").contains("«pestaña»") && about("list_sources").contains("without the extension"));
    let (_, found) = call(&mcp, "search_transcripts", json!({ "query": "presupuesto" })).await;
    assert_eq!(found["transcripts"][0]["id"], w.id);
    let (_, folders) = call(&mcp, "list_folders", json!({})).await;
    assert_eq!(folders["folders"][0]["name"], "Trabajo");
    let (failed, _) = call(&mcp, "move_transcript", json!({ "id": w.id, "folder": "Trabajo" })).await;
    assert!(!failed && w.asked.lock().unwrap().contains(&"move Some(\"Trabajo\")".into()));
    let (failed, why) = call(&mcp, "move_transcript", json!({ "id": w.id, "folder": "Nueva" })).await;
    assert!(failed && why.as_str().unwrap().contains("list_folders"));
    for tool in ["list_transcripts", "search_transcripts"] {
        let (_, found) = call(&mcp, tool, json!({ "query": "", "folder": "trabajo" })).await;
        assert_eq!((&found["total"], &found["transcripts"][0]["folder"]), (&json!(1), &json!("Trabajo")), "{tool}");
    }
    let (_, page) = call(&mcp, "get_transcript", json!({ "id": w.id, "from": 9 })).await;
    assert_eq!(page["content"], "[0:00:10] Speaker 2: El presupuesto sube.");
    let (failed, why) = call(&mcp, "get_transcript", json!({ "id": "nope" })).await;
    assert!(failed && why.as_str().unwrap().contains("no transcript"));
    let (failed, why) = call(&mcp, "start_recording", json!({ "source": "app", "id": "x" })).await;
    assert!(failed && why == "the user said no");
    let (_, recording) = call(&mcp, "start_recording", json!({ "source": "microphone" })).await;
    assert_eq!(recording["transcript_id"], "r");
    assert!(w.asked.lock().unwrap().iter().any(|a| a.contains(name) && a.ends_with("record")), "{name}");
    let resources = mcp.list_all_resources().await.unwrap();
    let one = resources.iter().find(|r| r.uri.ends_with(&w.id)).unwrap();
    let read = mcp.read_resource(ReadResourceRequestParams::new(one.uri.clone())).await.unwrap();
    assert!(serde_json::to_string(&read).unwrap().contains("El presupuesto sube."));
    mcp.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_works_over_http() {
    let w = world();
    let mut config = StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{}/mcp", w.port));
    config = config.auth_header(w.key.clone());
    config.custom_headers.insert("x-transcriber-client".parse().unwrap(), "Over-http".parse().unwrap());
    let mcp = me("over-http").serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
    use_it(mcp, "Over-http").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_works_through_the_bundled_program() {
    let w = world();
    let mut program = tokio::process::Command::new(env!("CARGO_BIN_EXE_transcriber-mcp"));
    program.env("TRANSCRIBER_API_PORT", w.port.to_string());
    let mcp = me("Claude").serve(TokioChildProcess::new(program).unwrap()).await.unwrap();
    use_it(mcp, "Claude").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bundled_program_says_so_if_the_app_is_off() {
    let mut program = tokio::process::Command::new(env!("CARGO_BIN_EXE_transcriber-mcp"));
    program.env("TRANSCRIBER_API_PORT", "1");
    let Err(e) = me("Claude").serve(TokioChildProcess::new(program).unwrap()).await else { panic!("connected") };
    assert!(format!("{e:?}").contains("settings"), "{e:?}");
}

/// On Windows the program opens the app itself, which mustn't write among the program's messages, nor keep the client
/// waiting for more once the program ends: the app goes on.
#[cfg(windows)]
#[test]
fn the_app_it_opens_keeps_out_of_its_messages() {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    use std::time::Duration;
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("transcriber-mcp.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_transcriber-mcp"), &program).unwrap();
    // a stand-in for the app: it writes as soon as it starts, and stays open until it's told to end
    let (code, app) = (folder.path().join("app.rs"), folder.path().join("transcriber.exe"));
    std::fs::write(
        &code,
        r#"fn main() {
            println!("noise");
            let here = std::env::current_exe().unwrap();
            std::fs::write(here.with_file_name("started"), "").unwrap();
            for _ in 0..900 {
                if here.with_file_name("end").exists() { break }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let _ = std::fs::write(here.with_file_name("ended"), "");
        }"#,
    )
    .unwrap();
    assert!(Command::new("rustc").arg(&code).arg("-o").arg(&app).status().unwrap().success());
    let mut running = Command::new(&program)
        .env("TRANSCRIBER_API_PORT", "1")
        .env("TRANSCRIBER_HOME", folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let hello =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "t" } } });
    writeln!(running.stdin.take().unwrap(), "{hello}").unwrap();
    let mut from = running.stdout.take().unwrap();
    let (to, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        from.read_to_string(&mut out).unwrap();
        to.send(out).unwrap();
    });
    // it gives the app 25 s to answer, and the stand-in would go on for 90
    let out = read.recv_timeout(Duration::from_secs(50));
    let (started, ended) = (folder.path().join("started").exists(), folder.path().join("ended").exists());
    std::fs::write(folder.path().join("end"), "").unwrap();
    running.wait().unwrap();
    assert!(started && !ended, "the stand-in wasn't open");
    let out = out.expect("the client was left waiting");
    let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "{out}");
    let answer: Value = serde_json::from_str(lines[0]).unwrap_or_else(|_| panic!("{out}"));
    assert!(answer["error"]["message"].as_str().unwrap().contains("settings"), "{answer}");
}
