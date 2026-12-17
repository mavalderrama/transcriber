//! The start screen: what to transcribe, and little else.
use crate::browser;
use crate::i18n::{fill, keys, tr};
use crate::settings::{self, Source};
use crate::skins::Home;
use crate::ui::theme::{self, icon};
use crate::workspace::{Start, Workspace};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use transcriber_core::language;
use transcriber_engine::models::{Model, store};
use transcriber_engine::recogniser::devices;

/// A menu entry that ticks the current choice and does something.
pub fn choice(
    menu: PopupMenu,
    label: impl Into<SharedString>,
    chosen: bool,
    pick: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenu {
    menu.item(PopupMenuItem::new(label).checked(chosen).on_click(move |_, window, cx| pick(window, cx)))
}

impl Workspace {
    pub fn home(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = settings::get(cx).source;
        let narrow = self.narrow;
        let listed = theme::look(cx).ui.home == Home::List;
        let card =
            |id: &'static str, source, name, label: &'static str, about: &'static str, cx: &mut Context<Self>| {
                let on = chosen == source;
                let p = theme::palette(cx);
                let (accent, hover) = (p.accent_text, p.hover);
                let card = !listed;
                div()
                    .id(id)
                    .test_support()
                    .flex()
                    .gap(theme::space(if card { 2. } else { 3. }))
                    .map(|d| {
                        if card {
                            d.flex_1()
                                .min_w(if narrow { relative(0.4).into() } else { Length::from(px(128.)) })
                                .flex_col()
                                .p(theme::space(4.))
                        } else {
                            d.items_center().px(theme::space(4.)).h(theme::row(44.))
                        }
                    })
                    .rounded(theme::corner(8.))
                    .border_1()
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.border_color(accent).bg(p.selected)
                        } else {
                            d.border_color(cx.theme().border).hover(move |s| s.bg(hover))
                        }
                    })
                    .child(icon(name).size(px(if card { 22. } else { 16. })).text_color(if on {
                        accent
                    } else {
                        cx.theme().muted_foreground
                    }))
                    .child(div().font_weight(FontWeight::MEDIUM).child(label))
                    .child(theme::note(about, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        settings::change(cx, |s| s.source = source);
                        this.refresh_sources(cx);
                    }))
            };
        let cards = div()
            .flex()
            .map(|d| if listed { d.flex_col() } else { d.flex_wrap() })
            .gap(theme::space(if listed { 1. } else { 3. }))
            .child(card(
                "mic",
                Source::Microphone,
                "mic",
                tr("Micrófono", "Microphone"),
                tr("Tu voz o la sala", "Your voice, or the room"),
                cx,
            ))
            .child(card(
                "app",
                Source::App,
                "app-window",
                tr("App o sistema", "App or system"),
                tr("Zoom, Safari, Música…", "Zoom, Safari, Music…"),
                cx,
            ))
            .child(card(
                "tab",
                Source::Tab,
                "globe",
                tr("Pestaña", "Tab"),
                tr("Solo una, de Chrome", "Just one, in Chrome"),
                cx,
            ))
            .child(card(
                "media",
                Source::Media,
                "audio-lines",
                tr("Archivo", "File"),
                tr("Audio, vídeo o podcast", "Audio, video or podcast"),
                cx,
            ));
        div().id("home").size_full().overflow_y_scroll().child(
            div().min_h_full().flex().flex_col().items_center().justify_center().p(theme::space(8.)).child(
                div()
                    .w_full()
                    .max_w(px(680.))
                    .flex()
                    .flex_col()
                    .gap(theme::space(6.))
                    .child(theme::title(tr("¿Qué quieres transcribir?", "What do you want to transcribe?")))
                    .child(cards)
                    .child(self.source_options(chosen, cx))
                    .child(self.transcription_options(cx))
                    .child(theme::note(
                        tr(
                            "También puedes arrastrar archivos a cualquier parte de la ventana. Todo se transcribe en esta Mac.",
                            "You can also drop files anywhere in the window. Everything is transcribed on this Mac.",
                        ),
                        cx,
                    )),
            ),
        )
    }

    /// The source in detail, with the one button that starts it.
    fn source_options(&self, source: Source, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.live(cx).is_some();
        let record = |cx: &mut Context<Self>| {
            Button::new("record")
                .primary()
                .icon(icon("circle-dot"))
                .label(if busy {
                    tr("Ya se está grabando", "Already recording")
                } else {
                    tr("Empezar a grabar", "Start recording")
                })
                .tooltip(keys("⌘R"))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| this.start(Start::Live(source), window, cx)))
        };
        let line = || div().flex().flex_wrap().items_center().gap(theme::space(3.));
        match source {
            Source::Microphone => {
                let (all, chosen) = (self.microphones.clone(), settings::get(cx).microphone.clone());
                let usual = tr("Micrófono predeterminado", "Default microphone");
                let name = all.iter().find(|m| Some(&m.id) == chosen.as_ref()).map(|m| m.name.clone());
                let pick = Button::new("pick-mic")
                    .outline()
                    .label(name.unwrap_or_else(|| usual.into()))
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        let menu = choice(menu, usual, chosen.is_none(), |_, cx| {
                            settings::change(cx, |s| s.microphone = None);
                        });
                        all.iter().fold(menu, |menu, m| {
                            let id = m.id.clone();
                            choice(menu, m.name.clone(), chosen.as_ref() == Some(&id), move |_, cx| {
                                settings::change(cx, |s| s.microphone = Some(id.clone()));
                            })
                        })
                    });
                line().child(record(cx)).child(pick).into_any_element()
            }
            Source::App => {
                let (all, chosen) = (self.apps.clone(), settings::get(cx).app.clone());
                let system = tr("Todo el sistema", "Whole system");
                let pick = Button::new("pick-app")
                    .outline()
                    .label(chosen.as_ref().map_or(system.into(), |(_, name)| name.clone()))
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        let menu =
                            choice(menu, system, chosen.is_none(), |_, cx| settings::change(cx, |s| s.app = None));
                        all.iter().fold(menu, |menu, a| {
                            let app = (a.bundle_id.clone(), a.name.clone());
                            let playing = if a.playing { tr("  ·  sonando", "  ·  playing") } else { "" };
                            let is_chosen = chosen.as_ref().is_some_and(|(id, _)| *id == a.bundle_id);
                            choice(menu, format!("{}{playing}", a.name), is_chosen, move |_, cx| {
                                settings::change(cx, |s| s.app = Some(app.clone()));
                            })
                        })
                    });
                let both = line().child(record(cx)).child(pick);
                let else_heard = what_else_is_heard(settings::get(cx).app.is_some(), cfg!(windows));
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::space(3.))
                    .child(both)
                    .child(about_my_voice(cx))
                    .children(else_heard.map(|text| theme::note(text, cx)))
                    .into_any_element()
            }
            Source::Tab => div()
                .flex()
                .flex_col()
                .gap(theme::space(3.))
                .child(tab_steps(cx))
                .child(about_my_voice(cx))
                .into_any_element(),
            Source::Media => {
                let along = settings::get(cx).play_along;
                let pace = |id, label, value, tip| {
                    Button::new(id)
                        .ghost()
                        .label(label)
                        .tooltip(tip)
                        .selected(along == value)
                        .on_click(move |_, _, cx| settings::change(cx, |s| s.play_along = value))
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::space(3.))
                    .child(
                        line()
                            .child(
                                Button::new("choose-file")
                                    .primary()
                                    .icon(icon("folder-open"))
                                    .label(tr("Elegir archivos…", "Choose files…"))
                                    .tooltip(keys("⌘O"))
                                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
                            )
                            .child(
                                Button::new("podcast")
                                    .outline()
                                    .icon(icon("headphones"))
                                    .label(tr("Buscar un podcast…", "Find a podcast…"))
                                    .disabled(self.fetch.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| this.find_podcast(window, cx))),
                            ),
                    )
                    .child(
                        line()
                            .gap(theme::space(1.))
                            .child(pace(
                                "ahead",
                                tr("Lo más rápido posible", "As fast as possible"),
                                false,
                                tr(
                                    "Transcribe el archivo entero y luego lo reproduces",
                                    "Transcribes it all, and then you play it",
                                ),
                            ))
                            .child(pace(
                                "along",
                                tr("Mientras se reproduce", "As it plays"),
                                true,
                                tr("Mejor si el audio mezcla idiomas", "Better if the audio mixes languages"),
                            )),
                    )
                    .into_any_element()
            }
        }
    }

    /// Language, model and speakers.
    fn transcription_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = settings::get(cx).clone();
        let model = s.model();
        let row = |name: &'static str, control: AnyElement, cx: &App| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme::space(4.))
                .px(theme::space(4.))
                .h(theme::row(44.))
                .child(div().text_color(cx.theme().foreground).child(name))
                .child(control)
        };
        let rule = |cx: &App| div().h(px(1.)).mx(theme::space(4.)).bg(cx.theme().border);
        theme::card(cx)
            .child(row(tr("Idioma", "Language"), language_menu(&model, cx).into_any_element(), cx))
            .child(rule(cx))
            .child(row(tr("Modelo", "Model"), model_menu(cx).into_any_element(), cx))
            .child(rule(cx))
            .child(row(
                tr("Distinguir hablantes", "Tell speakers apart"),
                Switch::new("speakers")
                    .checked(s.speakers)
                    .on_click(|on: &bool, _, cx| settings::change(cx, |s| s.speakers = *on))
                    .into_any_element(),
                cx,
            ))
            .when(model.clean, |d| {
                d.child(rule(cx)).child(row(
                    tr("Quitar muletillas y repeticiones", "Leave out fillers and repetitions"),
                    Switch::new("clean")
                        .checked(s.options.clean)
                        .on_click(|on: &bool, _, cx| settings::change(cx, |s| s.options.clean = *on))
                        .into_any_element(),
                    cx,
                ))
            })
    }
}

pub fn language_menu(model: &Model, cx: &App) -> impl IntoElement + use<> {
    let detect = tr("Detectar", "Detect");
    let chosen = settings::get(cx).options.language.clone();
    let (all, detects) = (language::of_model(&model.languages), model.detects);
    let label = match chosen.as_deref().and_then(language::name) {
        Some(name) => name,
        None if all.len() == 1 => all[0].1,
        None => detect,
    };
    Button::new("language")
        .small()
        .ghost()
        .label(label)
        .dropdown_caret(all.len() > 1)
        .disabled(all.len() < 2)
        .dropdown_menu(move |menu, _, _| {
            let menu = menu.scrollable(true).max_h(px(380.));
            let menu = if detects {
                choice(menu, detect, chosen.is_none(), |_, cx| settings::change(cx, |s| s.options.language = None))
            } else {
                menu
            };
            all.iter().fold(menu, |menu, &(code, name)| {
                choice(menu, name, chosen.as_deref() == Some(code), move |_, cx| {
                    settings::change(cx, |s| s.options.language = Some(code.into()));
                })
            })
        })
}

/// The models that are here, the device, and the way to more.
pub fn model_menu(cx: &App) -> impl IntoElement + use<> {
    let s = settings::get(cx);
    let (model, device) = (s.model(), s.device.here());
    let here: Vec<Model> = store().speech().into_iter().filter(|m| store().is_stored(m) || m.id == model.id).collect();
    Button::new("model")
        .small()
        .ghost()
        .label(format!("{} · {}", model.name, device.name()))
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            let menu = here.iter().fold(menu, |menu, m| {
                let absent = if store().is_stored(m) { "" } else { tr("  ·  por descargar", "  ·  to download") };
                let this = m.clone();
                choice(menu, format!("{}{absent}", m.name), m.id == model.id, move |_, cx| {
                    crate::hub::use_model(&this, cx);
                })
            });
            let menu = devices().iter().fold(menu.separator(), |menu, &d| {
                choice(menu, d.name(), d == device, move |_, cx| settings::change(cx, |s| s.device = d))
            });
            let more = tr("Más modelos…", "More models…");
            choice(menu.separator(), more, false, |_, cx| {
                crate::ui::settings::open(crate::ui::settings::Page::Models, cx)
            })
        })
}

/// What may be recorded besides the app that's chosen, which the user has to know beforehand: Windows doesn't hand over
/// the sound of some, and then it's their output that's heard.
pub fn what_else_is_heard(one_app: bool, windows: bool) -> Option<&'static str> {
    (one_app && windows).then(|| {
        tr(
            "Con algunas apps, como Teams, se graba todo lo que suene en la misma salida: también otras apps y avisos.",
            "With some apps, such as Teams, all that plays on the same output is recorded: other apps and alerts too.",
        )
    })
}

/// How to send a Chrome tab.
/// Whether the user is heard too, which isn't plain from choosing an app.
fn about_my_voice(cx: &App) -> Div {
    let text = if settings::get(cx).my_voice {
        tr(
            "Si es una llamada, como Slack o Google Meet, también se incluye tu voz.",
            "If it's a call, such as Slack or Google Meet, your voice is included too.",
        )
    } else {
        tr(
            "En las llamadas no se incluye tu voz. Se cambia en Ajustes › General.",
            "Your voice isn't included in calls. That's changed in Settings › General.",
        )
    };
    theme::note(text, cx)
}

/// Whether the other way, with the extension, is unfolded.
#[derive(Default)]
struct WithExtension(bool);
impl Global for WithExtension {}

pub fn tab_steps(cx: &App) -> impl IntoElement + use<> {
    let step = |n: u32, text: String| {
        div()
            .flex()
            .gap(theme::space(3.))
            .child(theme::badge(n.to_string(), cx))
            .child(div().flex_1().min_w_0().child(text))
    };
    let shown = cx.try_global::<WithExtension>().is_some_and(|e| e.0);
    let extension = shown.then(|| {
        let code = settings::get(cx).tab_code.clone().unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(theme::space(3.))
            .child(step(
                1,
                tr(
                    "Solo la primera vez: abre chrome://extensions en Chrome, activa el «Modo de desarrollador» y arrastra allí la carpeta de la extensión.",
                    "Only the first time: open chrome://extensions in Chrome, turn on “Developer mode” and drop the extension's folder there.",
                )
                .into(),
            ))
            .child(
                div().pl(px(34.)).child(
                    Button::new("show-extension")
                        .small()
                        .outline()
                        .icon(icon("folder"))
                        .label(tr("Mostrar la carpeta", "Show the folder"))
                        .on_click(|_, _, cx| show_extension(cx)),
                ),
            )
            .child(step(
                2,
                fill(
                    tr(
                        "En la pestaña que quieras, pulsa el icono de Transcriber, escribe el código {} y elige «Transcribir esta pestaña».",
                        "In the tab you want, click Transcriber's icon, enter the code {} and choose “Transcribe this tab”.",
                    ),
                    code,
                ),
            ))
    });
    div()
        .flex()
        .flex_col()
        .gap(theme::space(3.))
        .text_size(theme::type_size(theme::LABEL))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme::space(3.))
                .child(
                    Button::new("open-browser")
                        .primary()
                        .icon(icon("external-link"))
                        .label(tr("Abrir en Chrome", "Open in Chrome"))
                        .on_click(|_, window, cx| browser::open(window, cx)),
                )
                .child(
                    Button::new("copy-browser")
                        .outline()
                        .icon(icon("link"))
                        .label(tr("Copiar enlace", "Copy a link"))
                        .tooltip(tr("Para abrirlo en otro perfil o navegador", "To open it in another profile or browser"))
                        .on_click(|_, window, cx| browser::copy(window, cx)),
                ),
        )
        .child(theme::note(
            tr(
                "Se abre una página de esta Mac. Pulsa «Elegir una pestaña» y Chrome te preguntará cuál; deja activado compartir su audio. No hay que instalar nada.",
                "It opens a page from this Mac. Press “Choose a tab” and Chrome will ask which; leave sharing its audio on. There's nothing to install.",
            ),
            cx,
        ))
        .child(
            div().flex().child(
                Button::new("with-extension")
                    .small()
                    .ghost()
                    .icon(icon(if shown { "chevron-down" } else { "chevron-right" }))
                    .label(tr("Otra forma: con la extensión", "Another way: with the extension"))
                    .on_click(move |_, window, cx| {
                        cx.default_global::<WithExtension>().0 = !shown;
                        if settings::get(cx).tab_code.is_none() {
                            match settings::new_code() {
                                Ok(code) => settings::change(cx, |s| s.tab_code = Some(code)),
                                Err(e) => window.push_notification(Notification::error(e.to_string()), cx),
                            }
                        }
                        cx.refresh_windows();
                    }),
            ),
        )
        .children(extension)
}

/// Shows the extension's folder, to load it in Chrome.
fn show_extension(cx: &App) {
    let exe = std::env::current_exe().unwrap_or_default();
    // in the app's Resources on macOS, next to the program on Windows
    let bundled = match cfg!(target_os = "macos") {
        true => exe.parent().and_then(|p| p.parent()).map(|p| p.join("Resources/extension")),
        false => exe.parent().map(|p| p.join("extension")),
    };
    let source = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../extension"));
    cx.reveal_path(&bundled.filter(|p| p.is_dir()).unwrap_or(source));
}

#[cfg(test)]
mod tests {
    use super::what_else_is_heard;

    #[test]
    fn on_windows_its_told_that_more_than_the_app_may_be_recorded() {
        assert!(what_else_is_heard(true, true).unwrap().contains("Teams"));
        assert_eq!(what_else_is_heard(true, false), None);
        // the whole system is everything already
        assert_eq!(what_else_is_heard(false, true), None);
    }
}
