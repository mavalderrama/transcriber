//! The library: every transcript, in folders or by date, with what is under way on top.
use crate::hub::{Job, hub};
use crate::i18n::{fill, keys, size, tr};
use crate::settings;
use crate::transcript::clock;
use crate::ui::theme::{self, BAR, heading, icon, icon_button};
use crate::when;
use crate::workspace::Workspace;
use crate::{NewTranscript, OpenSettings, ToggleSidebar};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use transcriber_engine::history::{self, Entry, Folder, Kind};
use transcriber_engine::recogniser::Device;

pub fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Microphone => "mic",
        Kind::App => "app-window",
        Kind::Tab => "globe",
        Kind::File => "audio-lines",
        Kind::Podcast => "headphones",
    }
}

#[derive(Clone, PartialEq)]
pub enum Row {
    /// The heading of the folders.
    Folders,
    /// Where the name of a new one is written.
    NewFolder,
    /// A folder, and how many transcripts it has.
    Folder(usize, usize),
    /// A day, or a longer time.
    Group(String),
    Entry(usize),
}

/// A folder's name as it's written.
pub struct FolderNamed {
    /// The folder; `None` for a new one.
    id: Option<String>,
    /// The transcript that will go in it.
    moving: Option<String>,
    input: Entity<InputState>,
}

/// A transcript on its way to a folder, or out of one.
#[derive(Clone)]
struct Dragged {
    id: String,
    name: String,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(220.))
            .px(theme::space(2.))
            .py(theme::space(1.))
            .rounded(theme::corner(6.))
            .bg(theme::palette(cx).selected)
            .text_color(cx.theme().foreground)
            .truncate()
            .child(self.name.clone())
    }
}

impl Workspace {
    fn is_searching(&self, cx: &App) -> bool {
        !self.search.read(cx).value().trim().is_empty()
    }

    fn folder_of(&self, entry: &Entry) -> Option<&Folder> {
        self.folders.iter().find(|f| Some(&f.id) == entry.folder.as_ref())
    }

    /// The library as rows: the folders with what they have, and then a heading for each stretch of time with its
    /// transcripts. What is searched for is listed by time, wherever it is.
    pub fn rows(&self, cx: &App) -> Vec<Row> {
        let now = when::now();
        let mut last = None;
        let mut out = vec![];
        let searching = self.is_searching(cx);
        let numbers: HashMap<&str, usize> = self.folders.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
        let number = |e: &Entry| e.folder.as_ref().and_then(|f| numbers.get(f.as_str()).copied());
        if !searching && !(self.entries.is_empty() && self.folders.is_empty()) {
            out.push(Row::Folders);
            if self.folder_named.as_ref().is_some_and(|f| f.id.is_none()) {
                out.push(Row::NewFolder);
            }
            let mut inside = vec![vec![]; self.folders.len()];
            for (i, e) in self.entries.iter().enumerate() {
                if let Some(n) = number(e) {
                    inside[n].push(Row::Entry(i));
                }
            }
            let folded = &settings::get(cx).folded;
            for (i, (folder, inside)) in self.folders.iter().zip(inside).enumerate() {
                out.push(Row::Folder(i, inside.len()));
                if !folded.contains(&folder.id) {
                    out.extend(inside);
                }
            }
        }
        for (i, e) in self.entries.iter().enumerate() {
            if !searching && number(e).is_some() {
                continue;
            }
            let group = when::group(e.created_at, now);
            if last.as_ref() != Some(&group) {
                out.push(Row::Group(group.clone()));
                last = Some(group);
            }
            out.push(Row::Entry(i));
        }
        out
    }

    pub fn start_renaming(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(entry.name.clone()));
        input.focus_handle(cx).focus(window, cx);
        cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && let Some((id, _)) = this.renaming.take()
            {
                let name = input.read(cx).value();
                this.rename(&id, &name, cx);
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.focus.focus(window, cx);
                }
                cx.notify();
            }
        })
        .detach();
        self.renaming = Some((entry.id.clone(), input));
        cx.notify();
    }

    // ---- folders

    /// Puts a transcript in a folder, or out of any.
    pub fn put(&mut self, id: &str, folder: Option<&str>, cx: &mut Context<Self>) {
        if let Err(e) = history::move_to(id, folder) {
            self.error = Some(format!("{e:#}").into());
        }
        self.look_up(cx);
    }

    /// Asks for the name of a new folder, and puts a transcript in it.
    pub fn new_folder(&mut self, moving: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx)); // folders aren't listed in a search
        self.write_folder(None, moving, "", window, cx);
        self.list.scroll_to(ListOffset::default());
    }

    pub fn start_renaming_folder(&mut self, folder: &Folder, window: &mut Window, cx: &mut Context<Self>) {
        self.write_folder(Some(folder.id.clone()), None, &folder.name, window, cx);
    }

    fn write_folder(
        &mut self,
        id: Option<String>,
        moving: Option<String>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = tr("Nombre de la carpeta", "The folder's name");
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()).placeholder(hint));
        input.focus_handle(cx).focus(window, cx);
        cx.subscribe_in(&input, window, |this, input, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && let Some(FolderNamed { id, moving, .. }) = this.folder_named.take_if(|f| f.input == *input)
            {
                let name = input.read(cx).value().trim().to_owned();
                if !name.is_empty() {
                    this.name_folder(id, moving, &name);
                }
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.focus.focus(window, cx);
                }
                this.look_up(cx);
                this.relist(cx);
            }
        })
        .detach();
        self.folder_named = Some(FolderNamed { id, moving, input });
        self.relist(cx);
    }

    fn name_folder(&mut self, id: Option<String>, moving: Option<String>, name: &str) {
        let done = match id {
            Some(id) => history::rename_folder(&id, name),
            None => history::create_folder(name).and_then(|folder| match moving {
                Some(entry) => history::move_to(&entry, Some(&folder.id)),
                None => Ok(()),
            }),
        };
        if done.is_err() {
            let taken = tr("Ya hay una carpeta que se llama «{}».", "There's already a folder called “{}”.");
            self.error = Some(fill(taken, name).into());
        }
    }

    /// Deletes a folder: at once if it has nothing.
    pub fn ask_to_delete_folder(&mut self, folder: Folder, window: &mut Window, cx: &mut Context<Self>) {
        if !history::list().iter().any(|e| e.folder.as_ref() == Some(&folder.id)) {
            return self.delete_folder(&folder.id, cx);
        }
        let app = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, id) = (app.clone(), folder.id.clone());
            dialog
                .title(fill(tr("¿Borrar la carpeta «{}»?", "Delete the folder “{}”?"), &folder.name))
                .w(px(420.))
                .child(theme::note(
                    tr(
                        "Sus transcripciones no se borran: vuelven a la lista por fecha.",
                        "Its transcripts aren't deleted: they go back to the list by date.",
                    ),
                    cx,
                ))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel")
                                .label(tr("Cancelar", "Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("delete")
                                .danger()
                                .label(tr("Borrar la carpeta", "Delete the folder"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    app.update(cx, |this, cx| this.delete_folder(&id, cx));
                                }),
                        ),
                )
        });
    }

    fn delete_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Err(e) = history::delete_folder(id) {
            self.error = Some(format!("{e:#}").into());
        }
        settings::change(cx, |s| s.folded.retain(|f| f != id));
        self.look_up(cx);
    }

    fn fold(&mut self, id: &str, cx: &mut Context<Self>) {
        settings::change(cx, |s| match s.folded.iter().position(|f| f == id) {
            Some(i) => drop(s.folded.remove(i)),
            None => s.folded.push(id.to_owned()),
        });
        self.relist(cx);
    }

    pub fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mirrored = theme::is_mirrored(cx);
        let rows = self.rows(cx);
        let app = cx.entity();
        let searching = self.is_searching(cx);
        let list = list(self.list.clone(), move |i, _, cx| match rows.get(i) {
            Some(Row::Folders) => folders_heading(&app, cx),
            Some(Row::NewFolder) => folder_input(&app, cx).unwrap_or_else(|| div().into_any_element()),
            Some(Row::Folder(f, n)) => folder_row(&app, *f, *n, cx),
            Some(Row::Group(name)) => takes(None, &app, cx, heading(name.clone(), cx).id(("day", i)))
                .test_support()
                .w_full()
                .px(theme::space(4.))
                .pt(theme::space(4.))
                .pb(theme::space(1.))
                .into_any_element(),
            Some(Row::Entry(i)) => entry_row(&app, *i, cx),
            None => div().into_any_element(),
        });
        let running: Vec<AnyElement> = self
            .running
            .iter()
            .enumerate()
            .map(|(i, document)| {
                let d = document.read(cx);
                let t = d.shared.read();
                let (live, name, chosen) = (d.is_live(), d.entry.name.clone(), self.current.as_ref() == Some(document));
                let state = match t.progress {
                    Some(p) => format!("{:.0} %", p * 100.),
                    None => clock(t.loudness.duration()),
                };
                drop(t);
                let document = document.clone();
                row(("running", i).into(), chosen, cx)
                    .child(if live {
                        div().size(px(8.)).m(px(4.)).rounded_full().bg(cx.theme().danger).into_any_element()
                    } else {
                        icon("loader-circle").small().text_color(cx.theme().muted_foreground).into_any_element()
                    })
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(
                        div()
                            .text_size(theme::type_size(theme::SMALL))
                            .text_color(cx.theme().muted_foreground)
                            .child(state),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.show(Some(document.clone()), window, cx)))
                    .into_any_element()
            })
            .collect();
        let nothing = self.entries.is_empty().then(|| {
            theme::note(
                if searching {
                    tr("Nada coincide con la búsqueda.", "Nothing matches the search.")
                } else {
                    tr("Tus transcripciones aparecerán aquí.", "Your transcripts will appear here.")
                },
                cx,
            )
            .px(theme::space(4.))
            .pt(theme::space(4.))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                theme::drag_area("sidebar-bar")
                    .h(px(BAR))
                    .flex_none()
                    .flex()
                    .items_center()
                    .when(!mirrored, |d| d.justify_end())
                    .px(theme::space(3.))
                    .child(
                        theme::controls().child(
                            icon_button(
                                "hide-sidebar",
                                theme::panel_icon(mirrored),
                                tr("Ocultar la barra lateral  ⌥⌘S", "Hide the sidebar  ⌥⌘S"),
                            )
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::space(2.))
                    .px(theme::space(3.))
                    .pb(theme::space(2.))
                    .child(
                        Button::new("new")
                            .outline()
                            .icon(icon("plus"))
                            .label(tr("Nueva transcripción", "New transcript"))
                            .tooltip(keys("⌘N"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewTranscript), cx)),
                    )
                    .child(Input::new(&self.search).small().prefix(icon("search").small()).cleanable(true)),
            )
            .when(!running.is_empty(), |d| {
                d.child(
                    heading(tr("En curso", "Under way"), cx)
                        .px(theme::space(4.))
                        .pt(theme::space(2.))
                        .pb(theme::space(1.)),
                )
                .children(running)
            })
            .children(nothing)
            .child(list.flex_1().min_h_0())
            .children(self.working(cx))
            .child(self.footer(cx))
    }

    /// A download or another job under way.
    fn working(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(f) = &self.fetch {
            return Some(f.progress(cx));
        }
        let hub = hub(cx);
        let hub = hub.read(cx);
        if let Some(job) = &hub.job {
            return Some(job_progress(job, cx));
        }
        let error = self.error.clone().or_else(|| hub.error.clone().map(Into::into))?;
        Some(
            div()
                .flex()
                .items_start()
                .gap(theme::space(1.))
                .px(theme::space(4.))
                .py(theme::space(2.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::type_size(theme::NOTE))
                        .text_color(theme::palette(cx).red_text)
                        .child(error),
                )
                .child(icon_button("dismiss", "x", tr("Cerrar", "Dismiss")).xsmall().on_click(cx.listener(
                    |this, _, _, cx| {
                        this.error = None;
                        crate::hub::hub(cx).update(cx, |hub, _| hub.error = None);
                        cx.notify();
                    },
                )))
                .into_any_element(),
        )
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = settings::get(cx);
        let device = if s.device == Device::Gpu { "GPU" } else { "CPU" };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(theme::space(1.))
            .px(theme::space(3.))
            .py(theme::space(2.))
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("model-in-use")
                    .flex_1()
                    .min_w_0()
                    .px(theme::space(1.))
                    .cursor_pointer()
                    .text_size(theme::type_size(theme::NOTE))
                    .text_color(cx.theme().muted_foreground)
                    .child(div().truncate().child(format!("{} · {device}", s.model().name)))
                    .on_click(|_, _, cx| crate::ui::settings::open(crate::ui::settings::Page::Models, cx)),
            )
            .child(
                icon_button("settings", "settings", tr("Ajustes  ⌘,", "Settings  ⌘,"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
            )
    }
}

pub fn job_progress(job: &Job, cx: &App) -> AnyElement {
    let own = job.clone();
    progress(&job.name, job.done(), job.total(), move || own.cancel(), cx)
}

/// Something slow under way, with its bar and a way out.
pub fn progress(name: &str, done: u64, total: u64, cancel: impl Fn() + 'static, cx: &App) -> AnyElement {
    let part = if total > 0 { done as f32 / total as f32 * 100. } else { 0. };
    div()
        .flex()
        .flex_col()
        .gap(theme::space(1.))
        .px(theme::space(4.))
        .py(theme::space(2.))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::space(1.))
                .text_size(theme::type_size(theme::NOTE))
                .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                .child(
                    icon_button("cancel-job", "x", tr("Cancelar", "Cancel")).xsmall().on_click(move |_, _, _| cancel()),
                ),
        )
        .child(Progress::new("job").value(part).h(px(4.)))
        .child(theme::note(
            if total > 0 { fill(&fill(tr("{} de {}", "{} of {}"), size(done)), size(total)) } else { size(done) },
            cx,
        ))
        .into_any_element()
}

fn row(id: ElementId, chosen: bool, cx: &App) -> Stateful<Div> {
    let p = theme::palette(cx);
    let (selected, hover) = (p.selected, p.hover);
    div()
        .id(id)
        .mx(theme::space(2.))
        .px(theme::space(2.))
        .h(theme::row(32.))
        .flex()
        .items_center()
        .gap(theme::space(2.))
        .rounded(theme::corner(6.))
        .cursor_pointer()
        .map(|d| if chosen { d.bg(selected) } else { d.hover(move |s| s.bg(hover)) })
}

/// Takes in what is dropped on it: to a folder, or out of any.
fn takes(folder: Option<String>, app: &Entity<Workspace>, cx: &App, row: Stateful<Div>) -> Stateful<Div> {
    let (app, over) = (app.clone(), theme::palette(cx).selected);
    row.drag_over::<Dragged>(move |style, _, _, _| style.bg(over)).on_drop(move |dragged: &Dragged, _, cx| {
        cx.stop_propagation();
        app.update(cx, |this, cx| this.put(&dragged.id, folder.as_deref(), cx));
    })
}

fn folders_heading(app: &Entity<Workspace>, cx: &App) -> AnyElement {
    let app = app.clone();
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .pl(theme::space(4.))
        .pr(theme::space(3.))
        .pt(theme::space(3.))
        .child(heading(tr("Carpetas", "Folders"), cx))
        .child(
            icon_button("new-folder", "plus", tr("Nueva carpeta", "New folder"))
                .xsmall()
                .on_click(move |_, window, cx| app.update(cx, |this, cx| this.new_folder(None, window, cx))),
        )
        .into_any_element()
}

fn folder_input(app: &Entity<Workspace>, cx: &App) -> Option<AnyElement> {
    let input = &app.read(cx).folder_named.as_ref()?.input;
    Some(div().px(theme::space(2.)).child(Input::new(input).small()).into_any_element())
}

fn folder_row(app: &Entity<Workspace>, index: usize, count: usize, cx: &mut App) -> AnyElement {
    let this = app.read(cx);
    let Some(folder) = this.folders.get(index).cloned() else { return div().into_any_element() };
    if this.folder_named.as_ref().is_some_and(|f| f.id.as_ref() == Some(&folder.id)) {
        return folder_input(app, cx).unwrap_or_else(|| div().into_any_element());
    }
    let folded = settings::get(cx).folded.contains(&folder.id);
    let faint = cx.theme().muted_foreground;
    let (fold, menu_app, id) = (app.clone(), app.clone(), folder.id.clone());
    let line = takes(Some(folder.id.clone()), app, cx, row(("folder", index).into(), false, cx))
        .test_support()
        .child(icon(if folded { "chevron-right" } else { "chevron-down" }).xsmall().text_color(faint))
        .child(icon(if folded { "folder" } else { "folder-open" }).small().text_color(faint))
        .child(div().flex_1().min_w_0().truncate().child(folder.name.clone()))
        .child(div().flex_none().text_size(theme::type_size(theme::SMALL)).text_color(faint).child(count.to_string()))
        .on_click(move |_, _, cx| fold.update(cx, |this, cx| this.fold(&id, cx)))
        .context_menu(move |menu, _, _| {
            let (a, f) = (menu_app.clone(), folder.clone());
            let rename = PopupMenuItem::new(tr("Cambiar el nombre…", "Rename…")).on_click(move |_, window, cx| {
                let (a, f) = (a.clone(), f.clone());
                window.defer(cx, move |window, cx| {
                    a.update(cx, |this, cx| this.start_renaming_folder(&f, window, cx));
                });
            });
            let (a, f) = (menu_app.clone(), folder.clone());
            let delete = PopupMenuItem::new(tr("Borrar la carpeta…", "Delete the folder…")).danger().on_click(
                move |_, window, cx| {
                    a.update(cx, |this, cx| this.ask_to_delete_folder(f.clone(), window, cx));
                },
            );
            menu.item(rename).separator().item(delete)
        });
    div().w_full().child(line).into_any_element()
}

/// The folders a transcript can go to.
fn folders_menu(menu: PopupMenu, app: &Entity<Workspace>, entry: &Entry, folders: &[Folder]) -> PopupMenu {
    let to = |folder: Option<String>| {
        let (app, id) = (app.clone(), entry.id.clone());
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            app.update(cx, |this, cx| this.put(&id, folder.as_deref(), cx));
        }
    };
    let menu = folders.iter().fold(menu.scrollable(true).max_h(px(380.)), |menu, f| {
        let here = entry.folder.as_ref() == Some(&f.id);
        menu.item(PopupMenuItem::new(f.name.clone()).checked(here).on_click(to(Some(f.id.clone()))))
    });
    let menu = if folders.is_empty() { menu } else { menu.separator() };
    let (a, id) = (app.clone(), entry.id.clone());
    let new = PopupMenuItem::new(tr("Nueva carpeta…", "New folder…")).on_click(move |_, window, cx| {
        let (a, id) = (a.clone(), id.clone());
        window.defer(cx, move |window, cx| a.update(cx, |this, cx| this.new_folder(Some(id), window, cx)));
    });
    let menu = menu.item(new);
    if !folders.iter().any(|f| entry.folder.as_ref() == Some(&f.id)) {
        return menu;
    }
    menu.item(PopupMenuItem::new(tr("Sacar de la carpeta", "Take out of the folder")).on_click(to(None)))
}

/// The height of a transcript's lines in the list, by that of its type.
const LINES: f32 = 1.35;

/// What there's to know of a transcript in the list, under its name: when it was, and how long.
pub fn about(entry: &Entry, now: u64) -> String {
    format!("{} · {}", when::short(entry.created_at, now), clock(entry.duration))
}

fn entry_row(app: &Entity<Workspace>, index: usize, cx: &mut App) -> AnyElement {
    let this = app.read(cx);
    let Some(entry) = this.entries.get(index).cloned() else { return div().into_any_element() };
    let chosen = this.current.as_ref().is_some_and(|d| d.read(cx).entry.id == entry.id);
    if let Some((_, input)) = this.renaming.as_ref().filter(|r| r.0 == entry.id) {
        return div().px(theme::space(2.)).child(Input::new(input).small()).into_any_element();
    }
    let faint = cx.theme().muted_foreground;
    let (open, menu_app, menu_entry) = (app.clone(), app.clone(), entry.clone());
    let folder = this.folder_of(&entry).cloned();
    let (thinking, searching, folders) =
        (this.thinking.contains(&entry.id), this.is_searching(cx), this.folders.clone());
    let within = folder.as_ref().filter(|_| searching).map(|f| div().min_w_0().truncate().child(f.name.clone()));
    let dragged = Dragged { id: entry.id.clone(), name: entry.name.clone() };
    let unfinished = (!entry.complete)
        .then(|| theme::badge(tr("sin terminar", "unfinished"), cx).flex_shrink(1.).min_w_0().truncate());
    let line = row(("entry", index).into(), chosen, cx);
    let line = takes(folder.as_ref().map(|f| f.id.clone()), app, cx, line)
        .test_support()
        // two lines, which have to fit in the tightest skin
        .h(theme::row(46.).max((theme::type_size(theme::BODY) + theme::type_size(theme::SMALL)) * LINES + px(6.)))
        .when(folder.is_some() && !searching, |d| d.ml(theme::space(6.)))
        .on_drag(dragged, |d: &Dragged, _, _, cx| cx.new(|_| d.clone()))
        .child(icon(if thinking { "loader-circle" } else { kind_icon(entry.kind) }).small().text_color(faint))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_height(relative(LINES))
                .child(div().truncate().child(entry.name.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::space(2.))
                        .text_size(theme::type_size(theme::SMALL))
                        .text_color(faint)
                        // the whole of it: what else there is gives way
                        .child(div().id(("when", index)).test_support().flex_none().child(about(&entry, when::now())))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .justify_end()
                                .gap(theme::space(1.))
                                .children(within)
                                .children(unfinished),
                        ),
                ),
        )
        .on_click(move |_, window, cx| open.update(cx, |this, cx| this.open_entry(entry.clone(), window, cx)))
        .context_menu(move |menu, window, cx| {
            let (a, id) = (menu_app.clone(), menu_entry.id.clone());
            let suggest = PopupMenuItem::new(tr("Sugerir un nombre", "Suggest a name"))
                .disabled(thinking)
                .on_click(move |_, _, cx| a.update(cx, |this, cx| this.suggest_name(&id, None, true, cx)));
            let back = menu_entry.before.as_ref().map(|(name, _)| {
                let (a, id) = (menu_app.clone(), menu_entry.id.clone());
                PopupMenuItem::new(fill(tr("Volver a «{}»", "Go back to “{}”"), name))
                    .on_click(move |_, _, cx| a.update(cx, |this, cx| this.take_back(&id, cx)))
            });
            let (a, e) = (menu_app.clone(), menu_entry.clone());
            let rename = PopupMenuItem::new(tr("Cambiar el nombre…", "Rename…")).on_click(move |_, window, cx| {
                let e = e.clone();
                // once the menu has gone, or it would take the focus back
                let a = a.clone();
                window.defer(cx, move |window, cx| a.update(cx, |this, cx| this.start_renaming(&e, window, cx)));
            });
            let audio = menu_entry.audio.clone().filter(|p| p.exists());
            let (a, e) = (menu_app.clone(), menu_entry.clone());
            let delete = PopupMenuItem::new(tr("Borrar…", "Delete…"))
                .danger()
                .on_click(move |_, window, cx| a.update(cx, |this, cx| this.ask_to_delete(e.clone(), window, cx)));
            // names are suggested by macOS's own language model
            let menu = menu.item(rename);
            let menu = if cfg!(target_os = "macos") { menu.item(suggest) } else { menu };
            let menu = match back {
                Some(back) => menu.item(back),
                None => menu,
            };
            let (a, e, folders) = (menu_app.clone(), menu_entry.clone(), folders.clone());
            let menu = menu
                .separator()
                .submenu(tr("Mover a", "Move to"), window, cx, move |menu, _, _| folders_menu(menu, &a, &e, &folders));
            let menu = match audio {
                Some(path) => menu.item(
                    PopupMenuItem::new(tr("Mostrar el audio en el Finder", "Show the audio in Finder"))
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                ),
                None => menu,
            };
            menu.separator().item(delete)
        });
    div().w_full().child(line).into_any_element()
}
