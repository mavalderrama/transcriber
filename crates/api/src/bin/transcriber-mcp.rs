//! The MCP server that Claude and others start: passes each message to the app, opening it if it's closed.
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use transcriber_api::{CLIENT, key_file};

const OPENING: Duration = Duration::from_secs(25);
/// Longer than the user has to answer about a recording.
const ANSWER: Duration = Duration::from_secs(120);

/// What was settled when the client introduced itself.
#[derive(Default)]
struct Session {
    client: String,
    version: String,
}

fn port() -> u16 {
    transcriber_api::port()
}

fn is_up() -> bool {
    TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port()).into(), Duration::from_millis(500)).is_ok()
}

/// The app that this program is inside of.
#[cfg(target_os = "macos")]
fn app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Into::into)
}

/// The app that this program is next to.
#[cfg(windows)]
fn app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.with_file_name("transcriber.exe")).filter(|p| p.is_file())
}

/// Opens the app without bringing it to the front.
fn open(app: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/open").arg("-g").arg(app).status();
    // the app's own input and output stay apart from this program's, which are its messages with the client
    #[cfg(windows)]
    {
        keep_to_itself();
        let _ = std::process::Command::new(app)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// What this program starts gets every handle that can be inherited, even with others in their place: the app would hold
/// the client's end open after this one is gone, and the client wouldn't know it has ended.
#[cfg(windows)]
fn keep_to_itself() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    let own = [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()];
    for handle in own {
        // SAFETY: changes a flag of this process's own handles; one that isn't there is refused.
        let _ = unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

/// Opens the app behind the others, if it isn't open, and waits for it to answer.
fn wake() -> Result<(), String> {
    if is_up() {
        return Ok(());
    }
    if let Some(app) = app() {
        open(&app);
        let since = Instant::now();
        while since.elapsed() < OPENING {
            if is_up() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Err("Transcriber isn't answering. Open it and turn on “API and MCP” in its settings.".into())
}

fn pass(message: &str, parsed: &Value, session: &RwLock<Session>) -> Result<Option<Value>, String> {
    wake()?;
    let key = std::fs::read_to_string(key_file())
        .map_err(|_| "Transcriber has no key yet: turn on “API and MCP” in its settings.")?;
    let agent: ureq::Agent =
        ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(ANSWER)).build().into();
    let method = parsed["method"].as_str().unwrap_or_default();
    let params = &parsed["params"];
    let (client, version) = {
        let s = session.read().unwrap_or_else(|e| e.into_inner());
        let own = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
        (s.client.clone(), own.map_or_else(|| s.version.clone(), Into::into))
    };
    let mut request = agent
        .post(format!("http://127.0.0.1:{}/mcp", port()))
        .header("Authorization", format!("Bearer {}", key.trim()))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream");
    if !client.is_empty() {
        request = request.header(CLIENT, &client);
    }
    if method != "initialize" && !version.is_empty() {
        request = request.header("MCP-Protocol-Version", &version);
        // from this version on, what a request is about goes in its headers too
        if version.as_str() >= "2026-07-28" && !method.is_empty() {
            request = request.header("Mcp-Method", method);
            if let Some(name) = params["name"].as_str().or(params["uri"].as_str()).filter(|n| n.is_ascii()) {
                request = request.header("Mcp-Name", name);
            }
        }
    }
    let response = request.send(message).map_err(|e| format!("Transcriber didn't answer: {e}"))?;
    let status = response.status().as_u16();
    let body = response.into_body().read_to_string().map_err(|e| e.to_string())?;
    if status == 202 || body.trim().is_empty() {
        return Ok(None);
    }
    // one answer, as JSON or as a stream of events
    let answer = body.trim_start().strip_prefix('{').map(|_| body.clone()).or_else(|| {
        let mut data = body.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim);
        data.rfind(|d| d.starts_with('{')).map(Into::into)
    });
    let answer: Value =
        answer.and_then(|a| serde_json::from_str(&a).ok()).ok_or_else(|| format!("odd answer ({status})"))?;
    if answer.get("jsonrpc").is_none() {
        return Err(answer["error"].as_str().map_or_else(|| format!("refused ({status})"), Into::into));
    }
    Ok(Some(answer))
}

fn main() {
    let session = Arc::new(RwLock::new(Session::default()));
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let mut working = vec![];
    for line in std::io::stdin().lock().lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()) {
        let Ok(parsed) = serde_json::from_str::<Value>(&line) else { continue };
        let info = [&parsed["params"]["clientInfo"], &parsed["params"]["_meta"]["io.modelcontextprotocol/clientInfo"]];
        if let Some(name) = info.iter().find_map(|i| i["title"].as_str().or(i["name"].as_str())) {
            session.write().unwrap_or_else(|e| e.into_inner()).client = name.chars().filter(char::is_ascii).collect();
        }
        let first = parsed["method"] == "initialize";
        let (session, out) = (session.clone(), out.clone());
        let work = move || {
            let answer = pass(&line, &parsed, &session).unwrap_or_else(|why| {
                let id = parsed.get("id").filter(|_| parsed.get("method").is_some())?;
                Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": why } }))
            });
            let Some(answer) = answer else { return };
            if let Some(version) = answer["result"]["protocolVersion"].as_str().filter(|_| first) {
                session.write().unwrap_or_else(|e| e.into_inner()).version = version.into();
            }
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(out, "{answer}").and_then(|()| out.flush());
        };
        if first {
            work(); // what follows depends on it
        } else {
            working.push(std::thread::spawn(work));
            working.retain(|t| !t.is_finished());
        }
    }
    for t in working {
        let _ = t.join();
    }
}
