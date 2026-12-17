//! The app in a browser: opening it, what its pages look like, and the tabs they share.
use crate::document::Phase;
use crate::i18n::{fill, tr};
use crate::settings;
use crate::transcript::name;
use crate::ui::colour::hex;
use crate::ui::theme;
use crate::workspace::Workspace;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt, button::Button, button::ButtonVariants};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};
use std::sync::Arc;
use transcriber_audio::call::State;
use transcriber_web::{Live, LiveState, Server, Tab};

/// The server, from when a page is first opened until it's turned off.
#[derive(Default)]
pub struct Browser(pub Option<Server>);

impl Global for Browser {}

pub fn is_on(cx: &App) -> bool {
    cx.try_global::<Browser>().is_some_and(|b| b.0.is_some())
}

/// An address for a new page, with the server on.
pub fn invite(cx: &mut App) -> anyhow::Result<String> {
    let look = look(cx);
    let browser = cx.default_global::<Browser>();
    let server = match &mut browser.0 {
        Some(server) => server,
        none => none.insert(Server::start(tr("es", "en"))?),
    };
    server.set_look(look);
    server.invite()
}

/// Opens a page in the first browser there is that can share a tab.
pub fn open(window: &mut Window, cx: &mut App) {
    let address = match invite(cx) {
        Ok(address) => address,
        Err(e) => return window.push_notification(Notification::error(format!("{e:#}")), cx),
    };
    let opened = cx.background_spawn(async move { crate::platform::open_in_browser(&address) });
    window
        .spawn(cx, async move |cx| {
            if !opened.await {
                let _ = cx.update(|window, cx| {
                    let text = tr(
                        "No encuentro Chrome ni otro navegador que pueda compartir una pestaña.",
                        "There's no Chrome here, nor another browser that can share a tab.",
                    );
                    window.push_notification(Notification::error(text), cx);
                });
            }
        })
        .detach();
}

/// Copies the address of a new page, for another browser or profile.
pub fn copy(window: &mut Window, cx: &mut App) {
    match invite(cx) {
        Ok(address) => {
            cx.write_to_clipboard(ClipboardItem::new_string(address));
            let minutes = transcriber_web::TICKET.as_secs() / 60;
            let text =
                tr("Enlace copiado. Sirve una vez, durante {} minutos.", "Link copied. It works once, for {} minutes.");
            window.push_notification(Notification::success(fill(text, minutes)), cx);
        }
        Err(e) => window.push_notification(Notification::error(format!("{e:#}")), cx),
    }
}

/// The colours and type in use, as a page takes them.
fn look(cx: &App) -> Value {
    let (look, theme) = (theme::look(cx), cx.theme());
    let p = look.palette;
    let font = |f: &str| if f.starts_with('.') { "system-ui".into() } else { format!("\"{}\"", f.replace('"', "")) };
    let px = |n: f32| format!("{n}px");
    let own = look.transcript_font.as_ref().unwrap_or(&theme.font_family);
    json!({
        "dark": look.dark,
        "label": look.ui.speaker_label.key(),
        "wave": look.ui.wave.key(),
        "speakers": look.speakers.iter().map(|c| hex(*c)).collect::<Vec<_>>(),
        "variables": {
            "background": hex(p.background), "panel": hex(p.panel), "text": hex(p.text), "faint": hex(p.faint),
            "border": hex(theme.border), "accent": hex(p.accent), "on-accent": hex(p.on_accent),
            "accent-text": hex(p.accent_text), "hover": hex(p.hover), "red": hex(p.red), "on-red": hex(p.on_red),
            "red-text": hex(p.red_text), "font": font(&theme.font_family), "words-font": font(own),
            "size": px(f32::from(theme.font_size)), "words-size": px(settings::get(cx).text_size),
            "radius": px(f32::from(theme.radius)),
        },
    })
}

impl Workspace {
    /// Takes the tabs that pages share, and tells each page how its transcript goes.
    pub fn serve_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !is_on(cx) {
            return self.in_browser.clear();
        }
        let look = look(cx);
        let Some(server) = cx.global::<Browser>().0.as_ref() else { return };
        server.set_look(look);
        let tabs: Vec<Tab> = server.tabs.try_iter().collect();
        for tab in tabs {
            self.take_page_tab(tab, window, cx);
        }
        self.in_browser.retain(|(document, live)| {
            let Some(document) = document.upgrade() else { return false };
            if live.take_mute() {
                document.read(cx).voice.want(false);
            }
            live.set(state_of(document.read(cx)));
            Arc::strong_count(live) > 1 // until the page has another, or is closed
        });
    }

    fn take_page_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let (request, page) = tab.split();
        let Some(document) = self.take_tab(request, window, cx) else { return };
        let d = document.read(cx);
        let live = Live::new(d.shared.clone(), name, state_of(d));
        page.show(live.clone());
        self.in_browser.push((document.downgrade(), live));
    }
}

fn state_of(d: &crate::document::Document) -> LiveState {
    LiveState {
        busy: match d.phase {
            Phase::Busy(what) => Some(what.into()),
            _ => None,
        },
        running: d.is_running(),
        problem: d.problem.as_ref().map(|p| p.text.to_string()),
        title: d.entry.name.clone(),
        voice: match d.voice.state() {
            State::NoCall => None,
            state => Some(state == State::Heard),
        },
    }
}

/// What the settings say of it: the pages that are open, and how to close them.
pub fn sessions(cx: &App) -> Option<Div> {
    let server = cx.try_global::<Browser>()?.0.as_ref()?;
    let all = server.sessions().into_iter().map(|s| {
        let since = s.since.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let state = if s.connected { tr("abierta", "open") } else { tr("cerrada", "closed") };
        let id = s.id;
        div()
            .flex()
            .items_center()
            .gap(theme::space(3.))
            .child(div().flex_1().child(s.browser))
            .child(theme::note(format!("{} · {state}", crate::when::time(since)), cx))
            .child(Button::new(("close-page", id)).ghost().label(tr("Cerrar", "Close")).on_click(move |_, _, cx| {
                if let Some(server) = &cx.default_global::<Browser>().0 {
                    server.close(id);
                }
                cx.refresh_windows();
            }))
    });
    let all: Vec<Div> = all.collect();
    Some(
        theme::card(cx)
            .p(theme::space(4.))
            .gap(theme::space(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().child(tr("Páginas con acceso", "Pages let in")))
                    .child(Button::new("browser-off").outline().label(tr("Desactivar", "Turn off")).on_click(
                        |_, _, cx| {
                            cx.default_global::<Browser>().0 = None;
                            cx.refresh_windows();
                        },
                    )),
            )
            .map(|d| if all.is_empty() { d.child(theme::note(tr("Ninguna.", "None."), cx)) } else { d.children(all) }),
    )
}
