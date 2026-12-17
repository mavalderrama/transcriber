//! The app in a browser on this Mac: a page that shares one tab's sound, as the browser lets pages do, and shows its
//! transcript as it's made.
//!
//! Only this Mac can connect, and only the page itself: its address carries a ticket that works once, for a short time,
//! and is exchanged for a session that just that browser tab knows. A session only sees what it started.
mod http;
mod live;

pub use live::{Live, Names, State as LiveState};

use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::oneshot;
use transcriber_audio::tab::TabRequest;

pub const PORT: u16 = 47815;
/// How long an address can be opened for.
pub const TICKET: Duration = Duration::from_secs(120);

/// A tab that a page wants transcribed.
pub struct Tab {
    pub request: TabRequest,
    session: Arc<Session>,
}

/// The page that shares a tab.
pub struct Page(Arc<Session>);

impl Tab {
    pub fn split(self) -> (TabRequest, Page) {
        (self.request, Page(self.session))
    }
}

impl Page {
    /// Lets the page see how it goes.
    pub fn show(&self, live: Arc<Live>) {
        *lock(&self.0.live) = Some(live);
    }
}

/// A browser tab that has been let in.
pub(crate) struct Session {
    pub id: u64,
    pub browser: String,
    pub since: SystemTime,
    /// How many connections it has now.
    pub open: AtomicU64,
    pub live: Mutex<Option<Arc<Live>>>,
}

/// What the settings show of a session.
pub struct Opened {
    pub id: u64,
    pub browser: String,
    pub since: SystemTime,
    pub connected: bool,
}

pub(crate) struct State {
    pub port: u16,
    pub language: &'static str,
    /// Tickets that haven't been used, and until when they can be.
    tickets: Mutex<HashMap<String, Instant>>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    next: AtomicU64,
    /// The colours and type in use, and how many times they have changed.
    pub look: Mutex<(u64, Value)>,
    pub tabs: Sender<Tab>,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn secret() -> std::io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl State {
    /// Takes a ticket, which is then gone, and gives a session.
    pub fn enter(&self, ticket: &str, browser: String) -> Option<(String, Arc<Session>)> {
        let until = lock(&self.tickets).remove(ticket)?;
        if until < Instant::now() {
            return None;
        }
        let key = secret().ok()?;
        let session = Arc::new(Session {
            id: self.next.fetch_add(1, Relaxed),
            browser,
            since: SystemTime::now(),
            open: AtomicU64::new(0),
            live: Mutex::default(),
        });
        lock(&self.sessions).insert(key.clone(), session.clone());
        Some((key, session))
    }

    pub fn session(&self, key: &str) -> Option<Arc<Session>> {
        lock(&self.sessions).get(key).cloned()
    }
}

pub struct Server {
    pub tabs: Receiver<Tab>,
    state: Arc<State>,
    /// Dropping it ends the server, and with it every session.
    _stop: oneshot::Sender<()>,
}

impl Server {
    /// `language`: what the page is written in, `es` or `en`.
    pub fn start(language: &'static str) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).context("another Transcriber may be open")?;
        Self::start_on(listener, language)
    }

    pub fn start_on(listener: TcpListener, language: &'static str) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let (to, tabs) = channel();
        let (stop, stopped) = oneshot::channel::<()>();
        let state = Arc::new(State {
            port: listener.local_addr()?.port(),
            language,
            tickets: Mutex::default(),
            sessions: Mutex::default(),
            next: AtomicU64::new(1),
            look: Mutex::new((0, Value::Null)),
            tabs: to,
        });
        let router = http::router(state.clone());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        std::thread::Builder::new().name("web".into()).spawn(move || {
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).expect("set not to block");
                let result = tokio::select! {
                    result = async { axum::serve(listener, router).await } => result,
                    _ = stopped => Ok(()),
                };
                if let Err(e) = result {
                    eprintln!("web: {e}");
                }
            });
        })?;
        Ok(Self { tabs, state, _stop: stop })
    }

    /// An address that lets one browser tab in. What follows `#` isn't sent, nor kept in any server's log.
    pub fn invite(&self) -> Result<String> {
        let ticket = secret()?;
        let mut tickets = lock(&self.state.tickets);
        tickets.retain(|_, until| *until > Instant::now());
        tickets.insert(ticket.clone(), Instant::now() + TICKET);
        Ok(format!("http://127.0.0.1:{}/#{ticket}", self.state.port))
    }

    /// The colours and type the pages take.
    pub fn set_look(&self, look: Value) {
        let mut now = lock(&self.state.look);
        if now.1 != look {
            *now = (now.0 + 1, look);
        }
    }

    pub fn sessions(&self) -> Vec<Opened> {
        let opened = |s: &Arc<Session>| Opened {
            id: s.id,
            browser: s.browser.clone(),
            since: s.since,
            connected: s.open.load(Relaxed) > 0,
        };
        let mut all: Vec<Opened> = lock(&self.state.sessions).values().map(opened).collect();
        all.sort_by_key(|s| s.id);
        all
    }

    /// Ends a session: its page can do nothing more.
    pub fn close(&self, id: u64) {
        lock(&self.state.sessions).retain(|_, s| s.id != id);
    }

    #[doc(hidden)]
    pub fn expire_tickets(&self) {
        lock(&self.state.tickets).values_mut().for_each(|until| *until = Instant::now() - Duration::from_secs(1));
    }
}
