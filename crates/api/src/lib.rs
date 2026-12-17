//! Lets programs on this Mac use the app: a JSON API under `/v1`, and the same things as MCP tools under `/mcp`.
//!
//! Only this Mac can connect, and only with the key. What changes anything is asked of the app, through `Call`s; what
//! only reads comes straight from the library.
pub mod ops;

mod http;
mod tools;

use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::VecDeque;
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tokio::sync::oneshot;
use transcriber_engine::files;

pub const PORT: u16 = 47814;
/// Where the app listens: the usual port, or the one in `TRANSCRIBER_API_PORT`.
pub fn port() -> u16 {
    port_in(std::env::var("TRANSCRIBER_API_PORT").ok())
}

fn port_in(told: Option<String>) -> u16 {
    told.and_then(|p| p.parse().ok()).unwrap_or(PORT)
}

/// The header by which the bundled MCP program says who it works for.
pub const CLIENT: &str = "x-transcriber-client";

/// Why something wasn't done, with its HTTP status.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub status: u16,
    pub why: String,
}

impl Refusal {
    pub fn new(status: u16, why: impl Into<String>) -> Self {
        Self { status, why: why.into() }
    }
}

pub type Answer<T> = std::result::Result<T, Refusal>;
pub type Reply<T> = oneshot::Sender<Answer<T>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// By id, or the usual one.
    Microphone(Option<String>),
    /// By bundle id, or the whole system.
    App(Option<String>),
}

/// What the app is asked to do.
pub enum Call {
    Transcribe {
        path: PathBuf,
        language: Option<String>,
        client: String,
        reply: Reply<ops::Job>,
    },
    Job {
        id: String,
        reply: Reply<ops::Job>,
    },
    CancelJob {
        id: String,
        reply: Reply<ops::Job>,
    },
    Rename {
        id: String,
        title: String,
        reply: Reply<()>,
    },
    /// To a folder, by id, or out of any.
    Move {
        id: String,
        folder: Option<String>,
        reply: Reply<()>,
    },
    NameSpeaker {
        id: String,
        speaker: usize,
        name: String,
        reply: Reply<()>,
    },
    /// Only after the user says yes.
    Record {
        source: Source,
        client: String,
        reply: Reply<ops::Recording>,
    },
    StopRecording {
        reply: Reply<ops::Recording>,
    },
}

/// A request, for the user to see who has been doing what.
#[derive(Debug, Clone, Serialize)]
pub struct Logged {
    pub at: SystemTime,
    pub client: String,
    pub what: String,
    pub allowed: bool,
}

const LOG: usize = 50;

pub struct Server {
    /// Where it listens.
    pub port: u16,
    pub calls: Receiver<Call>,
    log: Arc<Mutex<VecDeque<Logged>>>,
    key: Arc<Mutex<String>>,
    /// Dropping it ends the server.
    _stop: oneshot::Sender<()>,
}

#[derive(Clone)]
pub(crate) struct State {
    pub key: Arc<Mutex<String>>,
    pub log: Arc<Mutex<VecDeque<Logged>>>,
    pub ops: ops::Ops,
    pub port: u16,
}

impl State {
    pub fn note(&self, client: &str, what: String, allowed: bool) {
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        note(&mut log, Logged { at: SystemTime::now(), client: client.into(), what, allowed });
    }
}

/// Adds a request, in the place of the same one if its client has only been repeating itself since: one that looks every
/// minute doesn't push out what others did.
fn note(log: &mut VecDeque<Logged>, new: Logged) {
    let mine = log.iter().take_while(|l| l.client == new.client).count();
    if let Some(i) = log.iter().take(mine).position(|l| l.what == new.what && l.allowed == new.allowed) {
        log.remove(i);
    }
    log.push_front(new);
    log.truncate(LOG);
}

impl Server {
    /// At a port; 0 for any that's free.
    pub fn start(port: u16, key: String) -> Result<Self> {
        Self::start_on(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).context("another Transcriber may be open")?, key)
    }

    pub fn start_on(listener: TcpListener, key: String) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (to, calls): (Sender<Call>, _) = channel();
        let (stop, stopped) = oneshot::channel();
        let (log, key) = (Arc::default(), Arc::new(Mutex::new(key)));
        let state = State { key: key.clone(), log: Arc::clone(&log), ops: ops::Ops::new(to), port };
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        std::thread::Builder::new().name("api".into()).spawn(move || {
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("set not to block");
                let serve = axum::serve(listener, http::router(state));
                let result = tokio::select! {
                    result = serve => result,
                    _ = stopped => Ok(()),
                };
                if let Err(e) = result {
                    eprintln!("api: {e}");
                }
            });
        })?;
        Ok(Self { port, calls, log, key, _stop: stop })
    }

    /// The latest requests, newest first.
    pub fn log(&self) -> Vec<Logged> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
    }

    pub fn use_key(&self, key: String) {
        *self.key.lock().unwrap_or_else(|e| e.into_inner()) = key;
    }
}

// ---- the key

pub fn key_file() -> PathBuf {
    files::folder().join("api-key")
}

/// The key, made the first time, in a file only this user can read.
pub fn key() -> Result<String> {
    match std::fs::read_to_string(key_file()) {
        Ok(key) if key.trim().len() >= 32 => Ok(key.trim().into()),
        _ => new_key(),
    }
}

/// Replaces the key: programs with the old one no longer get in.
pub fn new_key() -> Result<String> {
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes)?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    write_private(&key_file(), &key)?;
    Ok(key)
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    let partial = path.with_extension("tmp");
    let _ = std::fs::remove_file(&partial);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // on Windows the folder, in the user's profile, is already theirs alone
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&partial)?;
    #[cfg(unix)]
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(text.as_bytes())?;
    std::fs::rename(partial, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_asked_again_and_again_is_told_once() {
        let mut log = VecDeque::new();
        let mut ask = |client: &str, what: &str, allowed| {
            note(&mut log, Logged { at: SystemTime::now(), client: client.into(), what: what.into(), allowed });
            log.iter().map(|l: &Logged| format!("{} {} {}", l.client, l.what, l.allowed)).collect::<Vec<_>>()
        };
        ask("Claude", "search", true);
        ask("Obsidian", "list", true);
        ask("Obsidian", "folders", true);
        ask("Obsidian", "list", true);
        // the latest goes first, and what others did isn't pushed out
        assert_eq!(
            ask("Obsidian", "folders", true),
            ["Obsidian folders true", "Obsidian list true", "Claude search true"]
        );
        // being turned down is another thing
        assert_eq!(ask("Obsidian", "folders", false).len(), 4);
        // and once someone else asks, what comes later is new
        ask("Claude", "read", true);
        assert_eq!(ask("Obsidian", "list", true).len(), 6);
        for i in 0..200 {
            ask("Claude", &format!("read {i}"), true);
        }
        assert_eq!(ask("Claude", "end", true).len(), LOG);
    }

    #[test]
    fn the_port_can_be_another_if_its_a_port() {
        assert_eq!(port_in(None), PORT);
        assert_eq!(port_in(Some("5000".into())), 5000);
        assert_eq!(port_in(Some("x".into())), PORT);
    }
}
