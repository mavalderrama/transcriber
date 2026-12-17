#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod browser;
mod document;
mod fonts;
mod hub;
mod i18n;
mod link;
mod measure;
mod naming;
#[cfg(any(windows, test))]
mod one;
mod outside;
mod platform;
mod settings;
mod skins;
#[cfg(test)]
mod tests;
mod themes;
mod transcript;
mod translation;
mod ui;
mod when;
mod workspace;

use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use i18n::tr;
use ui::theme;
use workspace::{Start, Workspace};

actions!(
    transcriber,
    [
        Quit,
        CloseWindow,
        NewTranscript,
        OpenFile,
        ToggleRecording,
        Find,
        Export,
        CopyText,
        TogglePlay,
        Back,
        Forward,
        ToggleSidebar,
        ToggleInspector,
        ToggleFull,
        TranscribeAgain,
        OpenSettings,
        OriginalLook,
        Escape,
    ]
);

const CONTEXT: Option<&str> = Some("Transcriber");
/// Plain keys, which must not be taken from a field being written in.
const PLAIN: Option<&str> = Some("Transcriber && !Input");

pub fn begin(cx: &mut App) {
    gpui_kit::init(cx);
    cx.set_global(settings::Settings::load());
    cx.set_global(skins::Library::load(&Default::default()));
    skins::watch(cx);
    theme::apply(None, cx);
    hub::start(cx);
    cx.set_global(naming::Naming::default());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &OpenSettings, cx| ui::settings::open(ui::settings::Page::General, cx));
    cx.on_action(|_: &OriginalLook, cx| theme::choose_base(cx));
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    let keys = platform::KEYS;
    cx.bind_keys([
        KeyBinding::new(keys.quit, Quit, None),
        KeyBinding::new(keys.close, CloseWindow, None),
        KeyBinding::new(keys.settings, OpenSettings, None),
        KeyBinding::new(keys.new, NewTranscript, CONTEXT),
        KeyBinding::new(keys.open, OpenFile, CONTEXT),
        KeyBinding::new(keys.record, ToggleRecording, CONTEXT),
        KeyBinding::new(keys.find, Find, CONTEXT),
        KeyBinding::new(keys.export, Export, CONTEXT),
        KeyBinding::new(keys.copy_text, CopyText, CONTEXT),
        KeyBinding::new(keys.sidebar, ToggleSidebar, CONTEXT),
        KeyBinding::new(keys.inspector, ToggleInspector, CONTEXT),
        KeyBinding::new(keys.full, ToggleFull, CONTEXT),
        KeyBinding::new("escape", Escape, CONTEXT),
        KeyBinding::new("space", TogglePlay, PLAIN),
        KeyBinding::new("left", Back, PLAIN),
        KeyBinding::new("right", Forward, PLAIN),
    ]);
}

fn menus(cx: &mut App) {
    let item = MenuItem::action;
    cx.set_menus([
        Menu::new("Transcriber").items([
            MenuItem::action(tr("Ajustes…", "Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(tr("Salir de Transcriber", "Quit Transcriber"), Quit),
        ]),
        Menu::new(tr("Archivo", "File")).items([
            item(tr("Nueva transcripción", "New Transcript"), NewTranscript),
            MenuItem::action(tr("Abrir…", "Open…"), OpenFile),
            MenuItem::action(tr("Grabar o detener", "Record or Stop"), ToggleRecording),
            MenuItem::separator(),
            MenuItem::action(tr("Exportar el texto…", "Export the Text…"), Export),
            MenuItem::action(tr("Copiar el texto", "Copy the Text"), CopyText),
            MenuItem::separator(),
            MenuItem::action(tr("Cerrar la ventana", "Close Window"), CloseWindow),
        ]),
        Menu::new(tr("Visualización", "View")).items([
            MenuItem::action(tr("Buscar", "Search"), Find),
            MenuItem::action(tr("Barra lateral", "Sidebar"), ToggleSidebar),
            MenuItem::action(tr("Hablantes y detalles", "Speakers and Details"), ToggleInspector),
            MenuItem::action(tr("Solo el texto, a pantalla completa", "Just the Text, Full Screen"), ToggleFull),
            MenuItem::separator(),
            MenuItem::action(tr("Reproducir o pausar", "Play or Pause"), TogglePlay),
            MenuItem::separator(),
            MenuItem::action(tr("Volver al estilo original", "Back to the Original Look"), OriginalLook),
        ]),
    ]);
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = settings::get(cx);
        self.narrow = window.viewport_size().width < px(NARROW);
        let (sidebar, inspector) = self.sides(cx);
        let welcomed = s.welcomed;
        let p = theme::palette(cx);
        let (background, side) = (p.background, p.panel.opacity(0.82));
        let full = self.full;
        let mirrored = theme::is_mirrored(cx);
        let middle = match &self.current {
            Some(document) => {
                document.update(cx, |d, _| (d.full, d.sides) = (full, (sidebar, inspector)));
                document.clone().into_any_element()
            }
            None => {
                let page =
                    if welcomed { self.home(cx).into_any_element() } else { self.welcome(cx).into_any_element() };
                let show = (!sidebar).then(|| {
                    let tip = tr("Mostrar la barra lateral  ⌥⌘S", "Show the sidebar  ⌥⌘S");
                    theme::icon_button("show-sidebar", theme::panel_icon(mirrored), tip)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
                });
                let bar = theme::drag_area("home-bar").h(px(theme::BAR)).flex_none().flex().items_center();
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        bar.map(
                            |d| if mirrored { d.justify_end().pr(theme::space(3.)) } else { d.pl(px(theme::BUTTONS)) },
                        )
                        .child(theme::controls().children(show)),
                    )
                    .child(div().flex_1().min_h_0().child(page))
                    .into_any_element()
            }
        };
        let beside = self.inspector.clone().filter(|_| inspector);
        let left = sidebar.then(|| self.sidebar(cx).into_any_element());
        div()
            .id("workspace")
            .key_context("Transcriber")
            .track_focus(&self.focus)
            .size_full()
            .text_color(p.text)
            .text_size(theme::type_size(theme::BODY))
            .on_action(cx.listener(|this, _: &NewTranscript, window, cx| {
                this.refresh_sources(cx);
                this.show(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| this.choose_file(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleRecording, window, cx| this.toggle_recording(window, cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                settings::change(cx, |s| s.sidebar = true);
                this.search.focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Export, _, cx| this.with_current(cx, |d, cx| d.export("txt", cx))))
            .on_action(cx.listener(|this, _: &CopyText, _, cx| this.with_current(cx, |d, cx| d.copy(cx))))
            .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.with_current(cx, |d, cx| d.toggle_play(cx))))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.with_current(cx, |d, cx| d.seek(d.position - 5.0, cx))))
            .on_action(
                cx.listener(|this, _: &Forward, _, cx| this.with_current(cx, |d, cx| d.seek(d.position + 5.0, cx))),
            )
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                let (sidebar, inspector) = this.sides(cx);
                // where only one fits, it takes the other's place
                settings::change(cx, |s| {
                    s.sidebar = !sidebar;
                    s.inspector &= !(this.narrow && inspector);
                });
            }))
            .on_action(
                cx.listener(|_, _: &ToggleInspector, _, cx| settings::change(cx, |s| s.inspector = !s.inspector)),
            )
            .on_action(cx.listener(|this, _: &ToggleFull, window, cx| this.toggle_full(window, cx)))
            .on_action(cx.listener(|this, _: &TranscribeAgain, window, cx| {
                if let Some(entry) = this.current.as_ref().map(|d| d.read(cx).entry.clone()) {
                    this.start(Start::Again(entry), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.full {
                    this.toggle_full(window, cx);
                }
                this.with_current(cx, |d, cx| {
                    (d.selection, d.titling) = (None, None);
                    cx.notify();
                });
                (this.renaming, this.folder_named) = (None, None);
                this.relist(cx);
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.selected))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.open_paths(paths.paths().to_vec(), window, cx);
            }))
            .child({
                let left = left.map(|left| {
                    resizable_panel()
                        .size(px(260.))
                        .size_range(px(210.)..px(400.))
                        .child(div().size_full().bg(side).child(left))
                });
                let beside = beside.map(|inspector| {
                    resizable_panel()
                        .size(px(300.))
                        .size_range(px(260.)..px(420.))
                        .child(div().size_full().bg(background).child(inspector))
                });
                let (first, last) = if mirrored { (beside, left) } else { (left, beside) };
                // each keeps the widths it was given
                h_resizable(if mirrored { "panels-mirrored" } else { "panels" })
                    .when_some(first, |group, panel| group.child(panel))
                    .child(resizable_panel().child(div().size_full().bg(background).child(middle)))
                    .when_some(last, |group, panel| group.child(panel))
            })
    }
}

/// A window narrower than this has room for one panel beside the words.
const NARROW: f32 = 980.0;

impl Workspace {
    /// Whether the sidebar and the details are shown.
    fn sides(&self, cx: &App) -> (bool, bool) {
        let s = settings::get(cx);
        let inspector = s.inspector && !self.full && self.current.is_some();
        (s.sidebar && !self.full && !(self.narrow && inspector), inspector)
    }

    fn with_current(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut document::Document, &mut Context<document::Document>),
    ) {
        if let Some(document) = &self.current {
            document.update(cx, f);
        }
    }
}

fn first_size() -> Size<Pixels> {
    #[cfg(feature = "snapshot")]
    if let Some((w, h)) = std::env::var("TRANSCRIBER_SNAPSHOT_SIZE").ok().as_deref().and_then(|s| s.split_once('x')) {
        return size(px(w.parse().unwrap_or(1180.)), px(h.parse().unwrap_or(780.)));
    }
    size(px(1180.), px(780.))
}

fn main() {
    // for as long as the app is open
    #[cfg(windows)]
    let Some(_place) = platform::take_place() else { return };
    let app = gpui_kit::application().with_assets(ui::assets::Assets);
    app.on_open_urls(|links| link::OPENED.lock().unwrap_or_else(|e| e.into_inner()).extend(links));
    if platform::reset_key_is_held() {
        theme::start_plain();
    }
    app.run(|cx| {
        begin(cx);
        menus(cx);
        let (titlebar, app_owns_titlebar_drag) = platform::titlebar("Transcriber");
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, first_size(), cx)),
            window_min_size: Some(size(px(800.), px(520.))),
            titlebar: Some(titlebar),
            app_owns_titlebar_drag,
            window_background: if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        };
        let opening = gpui_kit::open_window(options, cx, |window, cx| {
            theme::apply(Some(window), cx);
            window.observe_window_appearance(|window, cx| theme::apply(Some(window), cx)).detach();
            cx.new(|cx| Workspace::new(window, cx))
        });
        cx.spawn(async move |cx| {
            if let Ok((main, _)) = opening.await {
                // the app ends with its main window, not with the settings
                cx.update(|cx| {
                    cx.on_window_closed(move |cx, closed| {
                        if closed == main.window_id() {
                            cx.quit();
                        }
                    })
                    .detach();
                });
            }
        })
        .detach();
        cx.activate(true);
    });
}
