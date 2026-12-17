//! The settings window.
use crate::hub::{hub, use_model};
use crate::i18n::{fill, keys, size, tr};
use crate::measure::{Load, memory};
use crate::naming::{Naming, why};
use crate::outside::Api;
use crate::settings;
use crate::ui::appearance::AppearancePage;
use crate::ui::home::tab_steps;
use crate::ui::sidebar::job_progress;
use crate::ui::theme::{self, BAR, badge, card, fact, heading, icon, icon_button, note};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;
use transcriber_engine::models::{self, CATALOG, HubFile, Model, Times, VOICE, store};
use transcriber_engine::recogniser::Device;
use transcriber_engine::{files, history, session};
use transcriber_translate::title::Status;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    General,
    Appearance,
    Models,
    Voices,
    Chrome,
    Api,
    Storage,
    Speed,
}

const PAGES: [(Page, &str, &str, &str); 8] = [
    (Page::General, "settings", "General", "General"),
    (Page::Appearance, "palette", "Apariencia", "Appearance"),
    (Page::Models, "box", "Modelos", "Models"),
    (Page::Voices, "users", "Voces", "Voices"),
    (Page::Chrome, "globe", "Navegador", "Browser"),
    (Page::Api, "plug", "API y MCP", "API and MCP"),
    (Page::Storage, "hard-drive", "Almacenamiento", "Storage"),
    (Page::Speed, "gauge", "Rendimiento", "Performance"),
];

struct Open(AnyWindowHandle, WeakEntity<SettingsWindow>);
impl Global for Open {}

pub struct SettingsWindow {
    page: Page,
    /// A Hugging Face address, and what was found there.
    address: Entity<InputState>,
    found: Vec<HubFile>,
    looking: bool,
    note: SharedString,
    load: Load,
    appearance: Entity<AppearancePage>,
    pub my_name: Entity<InputState>,
    /// Whether names can be suggested.
    titles: Status,
}

/// The page with this number, for pictures of them.
#[cfg(feature = "snapshot")]
pub fn numbered(page: usize) -> Page {
    PAGES.get(page).map_or(Page::General, |p| p.0)
}

/// Opens the settings at a page, or brings them to the front.
pub fn open(page: Page, cx: &mut App) {
    if let Some(Open(handle, view)) = cx.try_global::<Open>()
        && let (handle, Some(view)) = (*handle, view.upgrade())
        && handle.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return view.update(cx, |this, cx| {
            this.go_to(page, cx);
        });
    }
    let (titlebar, app_owns_titlebar_drag) = crate::platform::titlebar(tr("Ajustes", "Settings"));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size_of_window(), cx)),
        window_min_size: Some(gpui_kit::size(px(700.), px(440.))),
        titlebar: Some(titlebar),
        app_owns_titlebar_drag,
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| {
            #[allow(unused_mut)]
            let mut this = SettingsWindow::new(page, window, cx);
            #[cfg(feature = "snapshot")]
            this.edit_for_a_picture(window, cx);
            this
        })
    });
    cx.spawn(async move |cx| {
        if let Ok((handle, view)) = opening.await {
            cx.update(|cx| cx.set_global(Open(handle, view.downgrade())));
        }
    })
    .detach();
}

fn size_of_window() -> Size<Pixels> {
    #[cfg(feature = "snapshot")]
    if let Some(height) = std::env::var("TRANSCRIBER_SNAPSHOT_TALL").ok().and_then(|h| h.parse().ok()) {
        return gpui_kit::size(px(820.), px(height));
    }
    gpui_kit::size(px(820.), px(600.))
}

pub fn about(m: &Model) -> String {
    m.about.as_ref().map_or_else(String::new, |(es, en)| if tr("es", "en") == "es" { es.clone() } else { en.clone() })
}

/// What tells models apart, at a glance.
pub fn model_facts(m: &Model, cx: &App) -> Vec<Div> {
    let comma = |x: f32| {
        let text = format!("{x:.1} %");
        if tr("es", "en") == "es" { text.replace('.', ",") } else { text }
    };
    let error = m.error_es.map(|e| badge(format!("{} {}", comma(e), tr("de error", "errors")), cx));
    [error, Some(badge(size(m.bytes), cx))].into_iter().flatten().collect()
}

fn times(m: &Model) -> &'static str {
    match m.times {
        Times::Word => tr("Tiempos exactos por palabra", "Exact word times"),
        Times::Token => tr("Tiempos por fragmentos de palabra", "Times from pieces of words"),
        Times::Segment => tr(
            "Tiempos por frase: los de cada palabra son aproximados",
            "Times by sentence: each word's are approximate",
        ),
        Times::None => tr(
            "Sin tiempos: son aproximados, y separar hablantes funciona peor",
            "No times: they're approximate, and telling speakers apart works less well",
        ),
    }
}

/// Asks for a folder, and whether to bring the models along.
pub fn choose_folder(window: &mut Window, cx: &mut App) {
    let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
    let chosen = cx.prompt_for_paths(options);
    window
        .spawn(cx, async move |cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = cx.update(|window, cx| change_folder(Some(path), window, cx));
            }
        })
        .detach();
}

fn change_folder(to: Option<PathBuf>, window: &mut Window, cx: &mut App) {
    let here: Vec<Model> = all_models().into_iter().filter(|m| store().is_stored(m)).collect();
    let new = to.clone().unwrap_or_else(|| store().usual_folder());
    if here.is_empty() || new == store().folder() {
        return hub(cx).update(cx, |hub, cx| hub.change_folder(to, false, cx));
    }
    let total: u64 = here.iter().map(|m| m.bytes).sum();
    window.open_dialog(cx, move |dialog, _, cx| {
        let go = |id: &'static str, label: String, bring: bool| {
            let to = to.clone();
            Button::new(id).label(label).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                hub(cx).update(cx, |hub, cx| hub.change_folder(to.clone(), bring, cx));
            })
        };
        dialog
            .title(tr("¿Llevar también los modelos?", "Bring the models too?"))
            .w(px(480.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::space(3.))
                    .child(div().text_size(theme::type_size(theme::DETAIL)).child(new.display().to_string()))
                    .child(note(
                        tr(
                            "Si los mueves, se comprueba cada copia antes de borrar el original. Si los dejas, se quedan donde están y esta carpeta empieza con los modelos que ya tenga.",
                            "If you move them, each copy is checked before the original is deleted. If you leave them, they stay where they are, and this folder starts with the models it already has.",
                        ),
                        cx,
                    )),
            )
            .footer(
                DialogFooter::new()
                    .child(go("leave", tr("Dejarlos donde están", "Leave them").into(), false).ghost())
                    .child(go("bring", fill(tr("Mover {}", "Move {}"), size(total)), true).primary()),
            )
    });
}

fn can_name(cx: &mut App) -> Status {
    let status = cx.default_global::<Naming>().status.clone();
    status(None)
}

fn all_models() -> Vec<Model> {
    store().speech().into_iter().chain(store().find(VOICE)).collect()
}

#[cfg(feature = "snapshot")]
impl SettingsWindow {
    /// Opens the editor on the skin in use, for pictures of it.
    fn edit_for_a_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var_os("TRANSCRIBER_SNAPSHOT_EDIT").is_some()
            && let Some(id) = settings::get(cx).skin.clone()
        {
            self.appearance.update(cx, |a, cx| a.edit(&id, window, cx));
        }
    }
}

impl SettingsWindow {
    pub fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = "https://huggingface.co/…";
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        cx.subscribe(&address, |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.look(cx);
            }
        })
        .detach();
        cx.observe(&hub(cx), |_, _, cx| cx.notify()).detach();
        window.observe_window_appearance(|window, cx| theme::apply(Some(window), cx)).detach();
        cx.spawn(async move |this, cx| {
            while this
                .update(cx, |this: &mut Self, cx| {
                    (this.page == Page::Api
                        || this.page == Page::Chrome
                        || this.page == Page::Speed && this.load.sample())
                        && {
                            cx.notify();
                            true
                        }
                })
                .is_ok()
            {
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
        let own = settings::get(cx).my_name.clone();
        let my_name = cx.new(|cx| InputState::new(window, cx).default_value(own).placeholder(tr("Yo", "Me")));
        cx.subscribe(&my_name, |_, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let name = input.read(cx).value().trim().to_owned();
                settings::change(cx, |s| s.my_name = name);
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, _, cx| {
            this.titles = can_name(cx); // it may have been turned on meanwhile
            cx.notify();
        })
        .detach();
        let appearance = cx.new(|cx| AppearancePage::new(window, cx));
        cx.on_release(|this, cx| this.appearance.update(cx, |a, cx| a.stop_editing(cx))).detach();
        Self {
            page,
            address,
            found: vec![],
            looking: false,
            note: "".into(),
            load: Load::new(),
            appearance,
            my_name,
            titles: can_name(cx),
        }
    }

    fn go_to(&mut self, page: Page, cx: &mut Context<Self>) {
        self.appearance.update(cx, |a, cx| a.stop_editing(cx));
        (self.page, self.titles) = (page, can_name(cx));
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value().to_string();
        if address.trim().is_empty() || self.looking {
            return;
        }
        (self.looking, self.note) = (true, tr("Buscando…", "Looking…").into());
        self.found.clear();
        let work = cx.background_spawn(async move { models::look_up(&address) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.looking, this.note) = (false, "".into());
                match found {
                    Ok(files) => this.found = files,
                    Err(e) => this.note = format!("{e:#}").into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn general(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = settings::get(cx).my_voice;
        let calls = card(cx)
            .p(theme::space(4.))
            .gap(theme::space(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(tr("Incluir mi voz en las llamadas", "Include my voice in calls"))
                    .child(
                        Switch::new("my-voice")
                            .checked(on)
                            .on_click(|on: &bool, _, cx| settings::change(cx, |s| s.my_voice = *on)),
                    ),
            )
            .child(note(
                tr(
                    "Al grabar una app o una pestaña, tu micrófono se escucha solo mientras esa app lo usa. Siempre se ve al grabar, y ahí puedes quitarlo.",
                    "While recording an app or a tab, your microphone is heard only while that app uses it. It always shows as you record, and you can leave it out there.",
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(tr("Mi nombre en las transcripciones", "My name in transcripts"))
                    .child(div().w(px(200.)).child(Input::new(&self.my_name).small())),
            );
        let calls =
            div().flex().flex_col().gap(theme::space(3.)).child(heading(tr("LLAMADAS", "CALLS"), cx)).child(calls);
        let names = card(cx)
            .p(theme::space(4.))
            .gap(theme::space(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(tr("Poner nombre a las grabaciones al terminar", "Name recordings once they end"))
                    .child(
                        Switch::new("name-them")
                            .checked(settings::get(cx).name_them)
                            .on_click(|on: &bool, _, cx| settings::change(cx, |s| s.name_them = *on)),
                    ),
            )
            .child(note(
                tr(
                    "Según lo que se dijo, con el modelo de lenguaje de macOS: nada sale de esta Mac. Puedes volver al nombre anterior con clic derecho en la lista.",
                    "After what was said, with macOS's language model: nothing leaves this Mac. Right-click it in the list to go back to the name it had.",
                ),
                cx,
            ))
            .children(why(self.titles).map(|w| note(w, cx).text_color(cx.theme().foreground)));
        let names =
            div().flex().flex_col().gap(theme::space(3.)).child(heading(tr("NOMBRES", "NAMES"), cx)).child(names);
        div()
            .flex()
            .flex_col()
            .gap(theme::space(5.))
            // both are macOS's: the voice through Core Audio, the names from its language model
            .children(cfg!(target_os = "macos").then_some(calls))
            .children(cfg!(target_os = "macos").then_some(names))
            .child(heading(tr("ATAJOS", "SHORTCUTS"), cx))
            .child(
                card(cx).p(theme::space(4.)).gap(theme::space(2.)).children(
                    [
                        (tr("Nueva transcripción", "New transcript"), "⌘N"),
                        (tr("Abrir archivos", "Open files"), "⌘O"),
                        (tr("Grabar o detener", "Record or stop"), "⌘R"),
                        (tr("Buscar", "Search"), "⌘F"),
                        (tr("Reproducir o pausar", "Play or pause"), tr("Espacio", "Space")),
                        (tr("Copiar el texto", "Copy the text"), "⇧⌘C"),
                        (tr("Exportar", "Export"), "⌘E"),
                        (tr("Barra lateral", "Sidebar"), "⌥⌘S"),
                        (tr("Hablantes y detalles", "Speakers and details"), "⌥⌘I"),
                        (tr("Pantalla completa", "Full screen"), "⌃⌘F"),
                    ]
                    .map(|(what, key)| fact(what, keys(key), cx)),
                ),
            )
    }

    fn models(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let folder = store().folder();
        let usual = folder == store().usual_folder();
        let free = models::free_space(&folder).or_else(|| models::free_space(&files::folder()));
        let busy = hub(cx).read(cx).job.is_some();
        let available = store().is_available();
        let error = theme::palette(cx).red_text;
        let where_ = card(cx)
            .p(theme::space(4.))
            .gap(theme::space(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space(2.))
                    .child(icon("folder").small().text_color(cx.theme().muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::type_size(theme::DETAIL))
                            .child(folder.display().to_string()),
                    )
                    .child(
                        icon_button("reveal", "external-link", tr("Mostrar en el Finder", "Show in Finder"))
                            .disabled(!folder.is_dir())
                            .on_click(move |_, _, cx| cx.reveal_path(&store().folder())),
                    )
                    .when(!usual, |d| {
                        d.child(
                            Button::new("usual-folder")
                                .small()
                                .ghost()
                                .label(tr("Usar la habitual", "Use the usual one"))
                                .disabled(busy)
                                .on_click(|_, window, cx| change_folder(None, window, cx)),
                        )
                    })
                    .child(
                        Button::new("change-folder")
                            .small()
                            .outline()
                            .label(tr("Cambiar…", "Change…"))
                            .disabled(busy)
                            .on_click(|_, window, cx| choose_folder(window, cx)),
                    ),
            )
            .child(if available {
                note(
                    free.map(|f| fill(tr("{} libres en ese disco", "{} free on that disk"), size(f)))
                        .unwrap_or_default(),
                    cx,
                )
            } else {
                note(
                    tr(
                        "Esa carpeta no está. Si está en un disco externo, conéctalo; si no, elige otra.",
                        "That folder isn't there. If it's on an external disk, connect it; otherwise, choose another.",
                    ),
                    cx,
                )
                .text_color(error)
            });
        let added: Vec<Model> = store().speech().into_iter().filter(Model::is_added).collect();
        let offered: Vec<&Model> = CATALOG.iter().filter(|m| !m.is_small()).collect();
        let rows = |all: Vec<Model>, cx: &mut Context<Self>| {
            let mut list = card(cx);
            for (i, m) in all.iter().enumerate() {
                list = list.child(self.model_row(m, i > 0, cx));
            }
            list
        };
        let add = card(cx)
            .p(theme::space(4.))
            .gap(theme::space(3.))
            .child(note(
                tr(
                    "Cualquier modelo de voz en formato GGUF que entienda transcribe.cpp. Añade solo archivos de fuentes en las que confíes.",
                    "Any speech model in GGUF format that transcribe.cpp understands. Only add files from sources you trust.",
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .gap(theme::space(2.))
                    .child(div().flex_1().child(Input::new(&self.address).small().prefix(icon("link").small())))
                    .child(
                        Button::new("look")
                            .small()
                            .outline()
                            .label(tr("Buscar en Hugging Face", "Look on Hugging Face"))
                            .disabled(self.looking)
                            .on_click(cx.listener(|this, _, _, cx| this.look(cx))),
                    )
                    .child(
                        Button::new("import")
                            .small()
                            .outline()
                            .icon(icon("folder-open"))
                            .label(tr("Archivo…", "File…"))
                            .disabled(busy || !available)
                            .on_click(cx.listener(|_, _, _, cx| {
                                let options =
                                    PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
                                let chosen = cx.prompt_for_paths(options);
                                cx.spawn(async move |_, cx| {
                                    if let Ok(Ok(Some(paths))) = chosen.await
                                        && let Some(path) = paths.into_iter().next()
                                    {
                                        cx.update(|cx| hub(cx).update(cx, |hub, cx| hub.import(path, cx)));
                                    }
                                })
                                .detach();
                            })),
                    ),
            )
            .when(!self.note.is_empty(), |d| d.child(note(self.note.clone(), cx)))
            .children(self.found.iter().enumerate().map(|(i, f)| {
                let file = f.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space(3.))
                    .child(div().flex_1().min_w_0().truncate().text_size(theme::type_size(theme::DETAIL)).child(f.name().to_owned()))
                    .child(badge(size(f.bytes), cx))
                    .child(
                        Button::new(("add", i))
                            .small()
                            .outline()
                            .label(tr("Añadir", "Add"))
                            .disabled(busy || !available)
                            .on_click(move |_, _, cx| {
                                let file = file.clone();
                                hub(cx).update(cx, |hub, cx| hub.add_from_hub(file, cx));
                            }),
                    )
            }));
        let device = settings::get(cx).device;
        let devices = [(Device::Gpu, "GPU"), (Device::Cpu, "CPU")].map(|(d, label)| {
            Button::new(label)
                .small()
                .ghost()
                .label(label)
                .selected(d == device)
                .on_click(move |_, _, cx| settings::change(cx, |s| s.device = d))
        });
        div()
            .flex()
            .flex_col()
            .gap(theme::space(4.))
            .child(heading(tr("CARPETA DE LOS MODELOS", "MODELS' FOLDER"), cx))
            .child(where_)
            .when(!added.is_empty(), |d| {
                d.child(heading(tr("AÑADIDOS POR TI", "ADDED BY YOU"), cx)).child(rows(added, cx))
            })
            .child(heading(tr("CATÁLOGO", "CATALOG"), cx))
            .child(rows(offered.into_iter().cloned().collect(), cx))
            .child(note(
                tr(
                    "El error es el porcentaje de palabras mal reconocidas en español (FLEURS). Q4 es una versión más pequeña del mismo modelo, casi igual de precisa.",
                    "Errors are the share of words wrongly recognised in Spanish (FLEURS). Q4 is a smaller version of the same model, almost as accurate.",
                ),
                cx,
            ))
            .child(heading(tr("AÑADIR OTRO", "ADD ANOTHER"), cx))
            .child(add)
            .child(heading(tr("DÓNDE SE EJECUTA", "WHERE IT RUNS"), cx))
            .child(card(cx).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(theme::space(4.))
                    .h(theme::row(48.))
                    .child(tr("La GPU es varias veces más rápida", "The GPU is several times faster"))
                    .child(div().flex().gap(theme::space(1.)).children(devices)),
            ))
    }

    /// A model with its smaller file, if it has one, and what can be done with each.
    fn model_row(&self, m: &Model, rule: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let small = m.id.strip_suffix("/Q8_0").and_then(|id| store().find(&format!("{id}/Q4_K_M")));
        let languages = match m.languages.len() {
            0 => String::new(),
            1 => transcriber_core::language::name(&m.languages[0]).unwrap_or(&m.languages[0]).to_owned(),
            _ => {
                let n = transcriber_core::language::of_model(&m.languages).len();
                fill(tr("{} idiomas", "{} languages"), n)
            }
        };
        let speed = m.speed.map(|s| format!("{s:.0}×"));
        let facts = [Some(languages), speed, m.license.clone()].into_iter().flatten().filter(|t| !t.is_empty());
        let facts = facts.collect::<Vec<_>>().join("  ·  ");
        let text = about(m);
        div()
            .flex()
            .flex_col()
            .gap(theme::space(1.))
            .p(theme::space(4.))
            .when(rule, |d| d.border_t_1().border_color(cx.theme().border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space(2.))
                    .child(div().font_weight(FontWeight::MEDIUM).min_w_0().truncate().child(m.name.clone()))
                    .children(model_facts(m, cx))
                    .child(div().flex_1())
                    .children(small.map(|s| self.model_button(&s, "Q4", cx)))
                    .child(self.model_button(m, "", cx)),
            )
            .when(!text.is_empty(), |d| d.child(note(text, cx)))
            .child(note(facts, cx))
            .when(m.times != Times::Word, |d| d.child(note(times(m), cx)))
    }

    fn model_button(&self, m: &Model, prefix: &str, cx: &mut Context<Self>) -> AnyElement {
        let h = hub(cx);
        let h = h.read(cx);
        let label = |text: &str| if prefix.is_empty() { text.to_owned() } else { format!("{prefix}: {text}") };
        let id = |what: &str| ElementId::from(SharedString::from(format!("{what}-{}", m.id)));
        let model = m.clone();
        if let Some(job) = h.job.as_ref().filter(|j| j.model.as_ref() == Some(&m.id)) {
            let job = job.clone();
            return Button::new(id("cancel"))
                .small()
                .outline()
                .label(format!("{:.0} %  {}", job.part() * 100., tr("Cancelar", "Cancel")))
                .on_click(move |_, _, _| job.cancel())
                .into_any_element();
        }
        if h.is_waiting(m) {
            return badge(tr("en cola", "queued"), cx).into_any_element();
        }
        if !store().is_stored(m) {
            let download =
                label(&if prefix.is_empty() { tr("Descargar", "Download").to_owned() } else { size(m.bytes) });
            return Button::new(id("get"))
                .small()
                .outline()
                .label(download)
                .tooltip(fill(tr("Descargar {}", "Download {}"), size(m.bytes)))
                .disabled(!store().is_available() || m.origin.is_none())
                .on_click(move |_, _, cx| {
                    let model = model.clone();
                    hub(cx).update(cx, |hub, cx| hub.download(vec![model], None, cx));
                })
                .into_any_element();
        }
        let using = settings::get(cx).model().id == m.id;
        let pick = model.clone();
        div()
            .flex()
            .items_center()
            .child(if using {
                badge(label(tr("en uso", "in use")), cx).text_color(theme::palette(cx).green_text).into_any_element()
            } else {
                Button::new(id("use"))
                    .small()
                    .outline()
                    .label(label(tr("Usar", "Use")))
                    .on_click(move |_, _, cx| use_model(&pick, cx))
                    .into_any_element()
            })
            .child(icon_button(id("delete"), "trash", tr("Borrar de esta Mac", "Delete from this Mac")).on_click(
                move |_, window, cx| {
                    let model = model.clone();
                    window.open_dialog(cx, move |dialog, _, cx| {
                        let model = model.clone();
                        let text = if model.origin.is_some() {
                            tr("Podrás volver a descargarlo.", "You'll be able to download it again.")
                        } else {
                            tr(
                                "Lo añadiste desde un archivo, así que no se podrá volver a descargar.",
                                "You added it from a file, so it can't be downloaded again.",
                            )
                        };
                        dialog
                            .title(fill(tr("¿Borrar {}?", "Delete {}?"), &model.name))
                            .w(px(420.))
                            .child(note(text, cx))
                            .footer(
                                DialogFooter::new()
                                    .child(
                                        Button::new("cancel")
                                            .label(tr("Cancelar", "Cancel"))
                                            .on_click(|_, window, cx| window.close_dialog(cx)),
                                    )
                                    .child(Button::new("delete").danger().label(tr("Borrar", "Delete")).on_click(
                                        move |_, window, cx| {
                                            window.close_dialog(cx);
                                            hub(cx).update(cx, |hub, cx| hub.delete(&model, cx));
                                        },
                                    )),
                            )
                    });
                },
            ))
            .into_any_element()
    }

    fn voices(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let voices = session::load_voices();
        let mut rows = card(cx);
        let row = |i: usize, name: String, about: String, forget: Button, cx: &App| {
            div()
                .flex()
                .items_center()
                .gap(theme::space(3.))
                .px(theme::space(4.))
                .py(theme::space(3.))
                .when(i > 0, |d| d.border_t_1().border_color(cx.theme().border))
                .child(icon("user-round").text_color(cx.theme().muted_foreground))
                .child(div().flex_1().min_w_0().child(div().truncate().child(name)).child(note(about, cx)))
                .child(forget)
        };
        let forget = |i: usize| Button::new(("forget", i)).small().ghost().label(tr("Olvidar", "Forget"));
        let mut n = 0;
        for v in &voices.people {
            let name = v.name.clone();
            let button = forget(n).on_click(cx.listener(move |_, _, _, cx| {
                let mut voices = session::load_voices();
                voices.forget(&name);
                session::save_voices(&voices);
                cx.notify();
            }));
            let samples = fill(tr("{} muestras de voz", "{} voice samples"), v.prints.len());
            rows = rows.child(row(n, v.name.clone(), samples, button, cx));
            n += 1;
        }
        for a in &voices.acts {
            let (of, character) = (a.of.clone(), a.character.clone());
            let button = forget(n).on_click(cx.listener(move |_, _, _, cx| {
                let mut voices = session::load_voices();
                voices.forget_act(&of, &character);
                session::save_voices(&voices);
                cx.notify();
            }));
            let what = if a.character.is_empty() { tr("otra voz", "a voice") } else { &a.character };
            let about = fill(tr("Una voz que hace {}", "A voice done by {}"), &a.of);
            rows = rows.child(row(n, what.to_owned(), about, button, cx));
            n += 1;
        }
        div()
            .flex()
            .flex_col()
            .gap(theme::space(4.))
            .child(note(
                tr(
                    "Cuando pones nombre a un hablante, su voz se guarda aquí para reconocerla en otras transcripciones. No sale de esta Mac.",
                    "When you name a speaker, their voice is kept here, to recognise it in other transcripts. It stays on this Mac.",
                ),
                cx,
            ))
            .child(if n == 0 {
                note(tr("Todavía no hay voces.", "There are no voices yet."), cx).into_any_element()
            } else {
                rows.into_any_element()
            })
    }

    fn api(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = settings::get(cx).api;
        let api = cx.try_global::<Api>();
        let error = api.and_then(|a| a.error.clone());
        let log = api.and_then(|a| a.server.as_ref()).map(|s| s.log()).unwrap_or_default();
        let program = std::env::current_exe()
            .unwrap_or_default()
            .with_file_name(format!("transcriber-mcp{}", std::env::consts::EXE_SUFFIX));
        let program = program.display().to_string();
        let address = format!(
            "http://127.0.0.1:{}",
            api.and_then(|a| a.server.as_ref()).map_or(transcriber_api::PORT, |s| s.port)
        );
        let copy = |id: &'static str,
                    label: &'static str,
                    about: &'static str,
                    text: Box<dyn Fn(&str) -> String>,
                    cx: &App| {
            div()
                .flex()
                .items_center()
                .gap(theme::space(3.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(theme::type_size(theme::LABEL)).child(label))
                        .child(note(about, cx)),
                )
                .child(Button::new(id).small().outline().icon(icon("copy")).label(tr("Copiar", "Copy")).on_click(
                    move |_, window, cx| {
                        match transcriber_api::key() {
                            Ok(key) => cx.write_to_clipboard(ClipboardItem::new_string(text(&key))),
                            Err(e) => return window.push_notification(Notification::error(format!("{e:#}")), cx),
                        }
                        window.push_notification(Notification::success(tr("Copiado", "Copied")), cx);
                    },
                ))
        };
        let (p1, p2, a1, a2) = (program.clone(), program, address.clone(), address.clone());
        let connect = card(cx)
            .p(theme::space(4.))
            .gap(theme::space(4.))
            .child(copy(
                "copy-code",
                "Claude Code",
                tr("Un comando para pegar en la terminal", "A command to paste in the terminal"),
                Box::new(move |_| format!("claude mcp add --scope user transcriber -- \"{p1}\"")),
                cx,
            ))
            .child(copy(
                "copy-desktop",
                "Claude Desktop",
                tr("Para su archivo claude_desktop_config.json", "For its claude_desktop_config.json file"),
                Box::new(move |_| {
                    let config = json!({ "mcpServers": { "transcriber": { "command": p2 } } });
                    serde_json::to_string_pretty(&config).unwrap_or_default()
                }),
                cx,
            ))
            .child(copy(
                "copy-http",
                tr("Otros clientes MCP", "Other MCP clients"),
                tr("Cursor, VS Code, LM Studio… Incluye la clave", "Cursor, VS Code, LM Studio… Includes the key"),
                Box::new(move |key| {
                    let headers = json!({ "Authorization": format!("Bearer {key}") });
                    let server = json!({ "type": "http", "url": format!("{a1}/mcp"), "headers": headers });
                    let config = json!({ "mcpServers": { "transcriber": server } });
                    serde_json::to_string_pretty(&config).unwrap_or_default()
                }),
                cx,
            ))
            .child(copy(
                "copy-curl",
                tr("Tus scripts", "Your scripts"),
                tr(
                    "Un ejemplo con curl. La documentación está en /v1/openapi.json",
                    "An example with curl. It's documented in /v1/openapi.json",
                ),
                Box::new(move |key| format!("curl -H \"Authorization: Bearer {key}\" \"{a2}/v1/transcripts?limit=5\"")),
                cx,
            ));
        let keys = card(cx).p(theme::space(4.)).child(
            div()
                .flex()
                .items_center()
                .gap(theme::space(2.))
                .child(div().flex_1().child(div().child(tr("Clave", "Key"))).child(note(
                    tr(
                        "Al renovarla, los programas con la anterior dejan de entrar.",
                        "When renewed, programs with the old one no longer get in.",
                    ),
                    cx,
                )))
                .child(Button::new("copy-key").small().ghost().label(tr("Copiar", "Copy")).on_click(|_, _, cx| {
                    if let Ok(key) = transcriber_api::key() {
                        cx.write_to_clipboard(ClipboardItem::new_string(key));
                    }
                }))
                .child(Button::new("new-key").small().outline().label(tr("Renovar", "Renew")).on_click(cx.listener(
                    |_, _, window, cx| {
                        match transcriber_api::new_key() {
                            Ok(key) => {
                                if let Some(server) = cx.try_global::<Api>().and_then(|a| a.server.as_ref()) {
                                    server.use_key(key);
                                }
                                window
                                    .push_notification(Notification::success(tr("Clave renovada", "Key renewed")), cx);
                            }
                            Err(e) => window.push_notification(Notification::error(format!("{e:#}")), cx),
                        }
                        cx.notify();
                    },
                ))),
        );
        let requests = log.iter().take(12).map(|l| {
            let at = l.at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let what =
                if l.allowed { l.what.clone() } else { format!("{}  ·  {}", l.what, tr("rechazada", "refused")) };
            fact(format!("{}  {}", crate::when::time(at), l.client), what, cx)
        });
        let requests: Vec<Div> = requests.collect();
        div()
            .flex()
            .flex_col()
            .gap(theme::space(4.))
            .child(
                card(cx).p(theme::space(4.)).gap(theme::space(3.)).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(tr("Permitir que otros programas usen Transcriber", "Let other programs use Transcriber"))
                        .child(
                            Switch::new("api")
                                .checked(on)
                                .on_click(|on: &bool, _, cx| settings::change(cx, |s| s.api = *on)),
                        ),
                ).child(note(
                    tr(
                        "Programas de esta Mac, con la clave, podrán buscar y leer tus transcripciones, transcribir archivos y poner nombres. No pueden borrar nada. Para grabar, te preguntarán en pantalla cada vez.",
                        "Programs on this Mac, with the key, will be able to search and read your transcripts, transcribe files and change names. They can't delete anything. To record, they'll ask you on screen every time.",
                    ),
                    cx,
                )).child(note(
                    tr(
                        "Si conectas un modelo en la nube, como Claude, lo que lea de tus transcripciones sale de esta Mac hacia su proveedor.",
                        "If you connect a model in the cloud, such as Claude, what it reads of your transcripts leaves this Mac for its provider.",
                    ),
                    cx,
                ).text_color(cx.theme().foreground)),
            )
            .children(error.map(|e| note(e, cx).text_color(theme::palette(cx).red_text)))
            .when(on, |d| {
                d.child(heading(tr("CONECTAR", "CONNECT"), cx)).child(connect).child(keys).when(!requests.is_empty(), |d| {
                    d.child(heading(tr("ÚLTIMAS PETICIONES", "LATEST REQUESTS"), cx)).child(card(cx).p(theme::space(4.)).gap(theme::space(2.)).children(requests))
                })
            })
    }

    fn storage(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entries = history::list();
        let transcripts: u64 = entries.iter().map(|e| e.bytes()).sum();
        let models: u64 = all_models().iter().filter(|m| store().is_stored(m)).map(|m| m.bytes).sum();
        let podcasts = files::size_of(&files::folder().join("podcasts"));
        let recordings = entries.iter().filter(|e| e.recording().exists()).count();
        div()
            .flex()
            .flex_col()
            .gap(theme::space(4.))
            .child(
                card(cx)
                    .p(theme::space(4.))
                    .gap(theme::space(3.))
                    .child(fact(tr("Modelos", "Models"), size(models), cx))
                    .child(fact(
                        fill(tr("{} transcripciones", "{} transcripts"), entries.len())
                            + &fill(tr(" ({} con grabación)", " ({} with their recording)"), recordings),
                        size(transcripts),
                        cx,
                    ))
                    .child(fact(tr("Podcasts descargados", "Podcasts downloaded"), size(podcasts), cx)),
            )
            .child(
                div().flex().child(
                    Button::new("show-data")
                        .small()
                        .outline()
                        .icon(icon("folder"))
                        .label(tr("Mostrar en el Finder", "Show in Finder"))
                        .on_click(|_, _, cx| cx.reveal_path(&files::folder())),
                ),
            )
            .child(note(
                tr(
                    "Una hora grabada ocupa unos 115 MB. Las transcripciones se guardan hasta que las borres; al borrar una, se van también su grabación y su podcast.",
                    "An hour recorded takes about 115 MB. Transcripts are kept until you delete them; deleting one takes its recording and its podcast with it.",
                ),
                cx,
            ))
    }

    fn speed(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let h = hub(cx);
        let h = h.read(cx);
        let ms = |s: f64| format!("{:.0} ms", s * 1000.0);
        let results = h.benchmarks.iter().map(|(name, b)| {
            div()
                .flex()
                .flex_col()
                .child(fact(name.clone(), format!("{:.0}×  ·  {}", b.clip / b.total, ms(b.total)), cx))
                .child(note(
                    format!(
                        "{} {}  ·  {} {}",
                        tr("codificador", "encoder"),
                        ms(b.stages.encoder),
                        tr("decodificador", "decoder"),
                        ms(b.stages.decoder)
                    ),
                    cx,
                ))
        });
        let text: Vec<String> =
            h.benchmarks.iter().map(|(n, b)| format!("{n}: {} ({:.0}x)", ms(b.total), b.clip / b.total)).collect();
        let ready = settings::get(cx).missing().is_empty() && !h.benchmarking;
        div()
            .flex()
            .flex_col()
            .gap(theme::space(4.))
            .child(
                card(cx)
                    .p(theme::space(4.))
                    .gap(theme::space(3.))
                    .child(fact(tr("Memoria, con la de la GPU", "Memory, with the GPU's"), size(memory()), cx))
                    .child(fact(tr("Procesador", "Processor"), format!("{:.0} %", self.load.share * 100.0), cx)),
            )
            .child(heading("BENCHMARK", cx))
            .child(
                card(cx)
                    .p(theme::space(4.))
                    .gap(theme::space(3.))
                    .child(note(
                        tr(
                            "Transcribe un clip de 25 s en inglés varias veces con el modelo y el dispositivo elegidos, y da la mediana.",
                            "Transcribes a 25 s clip in English a few times with the model and device chosen, and gives the median.",
                        ),
                        cx,
                    ))
                    .children(results)
                    .child(
                        div()
                            .flex()
                            .gap(theme::space(2.))
                            .child(
                                Button::new("bench")
                                    .small()
                                    .outline()
                                    .loading(h.benchmarking)
                                    .label(fill(tr("Medir {}", "Measure {}"), settings::get(cx).model().name))
                                    .disabled(!ready)
                                    .on_click(|_, _, cx| hub(cx).update(cx, |hub, cx| hub.benchmark(cx))),
                            )
                            .when(!text.is_empty(), |d| {
                                d.child(
                                    Button::new("copy-bench")
                                        .small()
                                        .ghost()
                                        .label(tr("Copiar", "Copy"))
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(text.join("\n")));
                                        }),
                                )
                            }),
                    ),
            )
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let (selected, hover) = (p.selected, p.hover);
        let pages = PAGES.iter().enumerate().map(|(i, &(page, symbol, es, en))| {
            div()
                .id(("page", i))
                .test_support()
                .mx(theme::space(2.))
                .px(theme::space(2.))
                .h(theme::row(32.))
                .flex()
                .items_center()
                .gap(theme::space(2.))
                .rounded(theme::corner(6.))
                .cursor_pointer()
                .map(|d| if page == self.page { d.bg(selected) } else { d.hover(move |s| s.bg(hover)) })
                .child(icon(symbol).small().text_color(cx.theme().muted_foreground))
                .child(tr(es, en))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.go_to(page, cx);
                }))
        });
        let pages: Vec<_> = pages.collect();
        let name = PAGES.iter().find(|x| x.0 == self.page).map_or("", |x| tr(x.2, x.3));
        let body = match self.page {
            Page::General => self.general(cx).into_any_element(),
            Page::Appearance => self.appearance.clone().into_any_element(),
            Page::Models => self.models(cx).into_any_element(),
            Page::Voices => self.voices(cx).into_any_element(),
            Page::Chrome => div()
                .flex()
                .flex_col()
                .gap(theme::space(4.))
                .child(card(cx).p(theme::space(4.)).child(tab_steps(cx)))
                .children(crate::browser::sessions(cx))
                .into_any_element(),
            Page::Api => self.api(cx).into_any_element(),
            Page::Storage => self.storage(cx).into_any_element(),
            Page::Speed => self.speed(cx).into_any_element(),
        };
        let h = hub(cx);
        let h = h.read(cx);
        let job = h.job.as_ref().map(|job| job_progress(job, cx));
        let error = h.error.clone().map(|e| {
            div()
                .px(theme::space(5.))
                .py(theme::space(2.))
                .border_t_1()
                .border_color(cx.theme().border)
                .text_color(p.red_text)
                .child(e)
        });
        div()
            .size_full()
            .flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(theme::type_size(theme::BODY))
            .child(
                div()
                    .w(px(200.))
                    .flex_none()
                    .h_full()
                    .bg(p.panel)
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .child(theme::drag_area("settings-side-bar").h(px(BAR)))
                    .children(pages),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        theme::drag_area("settings-bar")
                            .h(px(BAR))
                            .flex_none()
                            .flex()
                            .items_center()
                            .px(theme::space(6.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(theme::type_size(theme::HEADING))
                            .child(name),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("settings-{name}")))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(div().px(theme::space(6.)).pb(theme::space(8.)).child(body)),
                    )
                    .children(error)
                    .children(job),
            )
    }
}
