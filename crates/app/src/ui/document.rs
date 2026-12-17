//! A transcript on screen: its title and what can be done with it, the words, and the player.
use crate::document::{Document, Fix, Phase};
use crate::i18n::tr;
use crate::settings::{self, View};
use crate::skins::Place;
use crate::ui::home::choice;
use crate::ui::theme::{self, BAR, icon, icon_button};
use crate::{CopyText, ToggleFull, ToggleInspector, ToggleSidebar};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use transcriber_audio::call::State;

/// The title, while it's being changed.
pub struct Titling(pub Entity<InputState>);

impl Render for Document {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // a recording is always shown in the same place, whatever the skin
        let recording = self.is_live() && self.is_running();
        let above = theme::look(cx).ui.player_position == Place::Top && !recording;
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!self.full, |d| d.child(self.header(cx)))
            .children(self.problem_bar(cx))
            .when(above, |d| d.child(self.player_bar(true, cx)))
            .child(self.transcript(window, cx))
            .when(!above, |d| d.child(self.player_bar(false, cx)))
    }
}

impl Document {
    fn edit_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(self.entry.name.clone()));
        input.focus_handle(cx).focus(window, cx);
        cx.subscribe(&input, |this, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) && this.titling.take().is_some() {
                let name = input.read(cx).value();
                this.rename(&name, cx);
                cx.notify();
            }
        })
        .detach();
        self.titling = Some(Titling(input));
        cx.notify();
    }

    fn header(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = settings::get(cx);
        let (view, (sidebar, inspector)) = (s.view, self.sides);
        let mirrored = theme::is_mirrored(cx);
        // the window's buttons are over whichever panel is leftmost
        let leftmost = if mirrored { !inspector } else { !sidebar };
        let title = match &self.titling {
            Some(Titling(input)) => div().w(px(320.)).child(Input::new(input).small()).into_any_element(),
            None => div()
                .id("title")
                .test_support()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(theme::type_size(theme::HEADING))
                .cursor_text()
                .child(self.entry.name.clone())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.edit_title(window, cx)))
                .into_any_element(),
        };
        let tab = |id, label, value| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .selected(view == value)
                .on_click(move |_, _, cx| settings::change(cx, |s| s.view = value))
        };
        let document = cx.entity();
        let empty = self.shown.is_empty();
        let export = Button::new("export")
            .small()
            .ghost()
            .icon(icon("share"))
            .tooltip(tr("Exportar  ⌘E", "Export  ⌘E"))
            .disabled(empty)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |menu, label: &'static str, extension: &'static str| {
                    let document = document.clone();
                    choice(menu, label, false, move |_, cx| document.update(cx, |d, cx| d.export(extension, cx)))
                };
                let menu = item(menu, tr("Texto…", "Text…"), "txt");
                let menu = item(menu, tr("Subtítulos (SRT)…", "Subtitles (SRT)…"), "srt");
                let menu = item(menu, "JSON…", "json").separator();
                let document = document.clone();
                choice(
                    menu,
                    tr("Copiar enlace con estos ajustes", "Copy a link with these settings"),
                    false,
                    move |_, cx| {
                        let d = document.read(cx);
                        let link = crate::link::write(settings::get(cx), d.entry.address.as_deref(), d.position);
                        cx.write_to_clipboard(ClipboardItem::new_string(link));
                    },
                )
            });
        let mut show = (!sidebar).then(|| {
            icon_button(
                "show-sidebar",
                theme::panel_icon(mirrored),
                tr("Mostrar la barra lateral  ⌥⌘S", "Show the sidebar  ⌥⌘S"),
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx))
        });
        let details = icon_button(
            "inspector",
            theme::panel_icon(!mirrored),
            tr("Hablantes y detalles  ⌥⌘I", "Speakers and details  ⌥⌘I"),
        );
        let mut details = Some(
            details.selected(inspector).on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleInspector), cx)),
        );
        theme::drag_area("document-bar")
            .h(px(BAR))
            .flex_none()
            .flex()
            .items_center()
            .gap(theme::space(2.))
            .pr(theme::space(3.))
            .map(
                |d| {
                    if leftmost { d.pl(px(theme::BUTTONS)) } else { d.pl(theme::space(if mirrored { 3. } else { 5. })) }
                },
            )
            .border_b_1()
            .border_color(cx.theme().border)
            .when(mirrored, |d| d.child(theme::controls().child(details.take().expect("placed once"))))
            .when(!mirrored, |d| d.children(show.take().map(|b| theme::controls().child(b))))
            .child(title)
            .child(div().flex_1())
            .child(
                theme::controls()
                    .child(tab("script", tr("Guion", "Script"), View::Script))
                    .child(tab("timeline", tr("Tiempo", "Timeline"), View::Timeline))
                    .child(div().w(px(1.)).h_4().mx(theme::space(1.)).bg(cx.theme().border))
                    // the translation is Apple's: there is none elsewhere
                    .children(cfg!(target_os = "macos").then(|| self.translation_menu(cx)))
                    .child(
                        icon_button("copy", "copy", tr("Copiar el texto  ⇧⌘C", "Copy the text  ⇧⌘C"))
                            .disabled(empty)
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(CopyText), cx)),
                    )
                    .child(export)
                    .child(
                        icon_button(
                            "full",
                            "maximize",
                            tr("Solo el texto, a pantalla completa  ⌃⌘F", "Just the text, full screen  ⌃⌘F"),
                        )
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleFull), cx)),
                    )
                    .children(details)
                    .children(show),
            )
    }

    fn problem_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let silent = self.is_silent(cx);
        let problem = self.problem.clone().or(silent).or_else(|| self.is_unheard())?;
        let fix = problem.fix.map(|fix| {
            let (label, action): (_, fn(&mut App)) = match fix {
                Fix::MicrophonePermission => (tr("Abrir Ajustes del Sistema", "Open System Settings"), |cx| {
                    cx.open_url(crate::platform::MICROPHONE_SETTINGS);
                }),
                Fix::AudioPermission => (tr("Abrir Ajustes del Sistema", "Open System Settings"), |cx| {
                    cx.open_url(crate::platform::AUDIO_SETTINGS);
                }),
                Fix::Models => (tr("Ver los modelos", "See the models"), |cx| {
                    crate::ui::settings::open(crate::ui::settings::Page::Models, cx)
                }),
            };
            Button::new("fix").small().outline().label(label).on_click(move |_, _, cx| action(cx))
        });
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(theme::space(3.))
                .px(theme::space(5.))
                .py(theme::space(2.))
                .bg(cx.theme().muted)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(icon("triangle-alert").small().text_color(theme::palette(cx).red_text))
                .child(div().flex_1().min_w_0().text_size(theme::type_size(theme::DETAIL)).child(problem.text))
                .children(fix)
                .when(self.problem.is_some(), |d| {
                    d.child(icon_button("dismiss-problem", "x", tr("Cerrar", "Dismiss")).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.problem = None;
                            cx.notify();
                        },
                    )))
                }),
        )
    }

    /// There's a call, and the user's own voice can't be heard.
    fn is_unheard(&self) -> Option<crate::document::Problem> {
        let text = tr(
            "Tu voz no se está grabando: Transcriber no puede usar el micrófono.",
            "Your voice isn't being recorded: Transcriber can't use the microphone.",
        );
        let problem = crate::document::Problem { text: text.into(), fix: Some(Fix::MicrophonePermission) };
        (self.voice.state() == State::Denied).then_some(problem)
    }

    /// Nothing but digital silence is arriving: most likely a permission is missing.
    fn is_silent(&self, _: &App) -> Option<crate::document::Problem> {
        use transcriber_engine::history::Kind;
        let t = self.shared.read();
        if self.phase != Phase::Running || !self.is_live() || t.any_sound || t.loudness.duration() < 4.0 {
            return None;
        }
        let (text, fix) = match self.entry.kind {
            Kind::Microphone => {
                let text = tr("No llega sonido del micrófono.", "No sound is arriving from the microphone.");
                (text, Some(Fix::MicrophonePermission))
            }
            Kind::App => {
                let text = tr(
                    "No llega sonido. Comprueba que algo esté sonando y que Transcriber tenga permiso.",
                    "No sound is arriving. Check that something is playing, and that Transcriber is allowed.",
                );
                (text, Some(Fix::AudioPermission))
            }
            _ => (tr("La pestaña está en silencio.", "The tab is silent."), None),
        };
        Some(crate::document::Problem { text: text.into(), fix })
    }

    /// What stands in for the words until there are some.
    pub fn blank(&self, cx: &App) -> AnyElement {
        let text = match self.phase {
            Phase::Busy(what) => what,
            Phase::Running => tr(
                "Las palabras aparecerán aquí a medida que se reconozcan.",
                "Words appear here as they are recognised.",
            ),
            Phase::Idle => tr("No se reconoció ninguna palabra.", "No words were recognised."),
        };
        div().text_color(cx.theme().muted_foreground).child(text).into_any_element()
    }
}
