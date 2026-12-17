//! Under the words: the whole recording as a wave, and playing it; or, while recording, how it goes.
use crate::document::{Document, Phase};
use crate::i18n::{keys, tr};
use crate::settings;
use crate::skins::{Place, Wave};
use crate::transcript::{clock, fill_quad};
use crate::ui::home::choice;
use crate::ui::theme::{self, icon, icon_button};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use transcriber_audio::call::State;
use transcriber_core::silence;

const SPEEDS: [f32; 6] = [0.75, 1.0, 1.25, 1.5, 2.0, 3.0];
const WAVE: f32 = 44.0;

impl Document {
    pub fn player_bar(&mut self, above: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let live = self.is_live() && self.is_running();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(theme::space(2.))
            .px(theme::space(5.))
            .pt(theme::space(3.))
            .pb(theme::space(3.))
            .map(|d| if above { d.border_b_1() } else { d.border_t_1() })
            .border_color(cx.theme().border)
            .child(self.wave(live, cx))
            .child(if live { self.recording(cx).into_any_element() } else { self.controls(cx).into_any_element() })
    }

    fn recording(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let heard = self.shared.read().loudness.duration();
        let what = match self.phase {
            Phase::Busy(what) => what.into(),
            _ => match &self.client {
                Some(client) => format!("{} {client}", tr("Grabando para", "Recording for")),
                None => tr("Grabando", "Recording").into(),
            },
        };
        let voice = self.voice.state();
        let what = match voice {
            _ if matches!(self.phase, Phase::Busy(_)) => what,
            State::NoCall => what,
            State::Heard => format!("{what}{}", tr(", también tu voz", ", your voice too")),
            State::LeftOut | State::Denied => format!("{what}{}", tr(", sin tu voz", ", without your voice")),
        };
        let tip = match voice {
            State::Heard => tr(
                "Quitar mi voz. Silenciarte en la llamada no siempre te silencia aquí.",
                "Leave my voice out. Muting yourself in the call doesn't always mute you here.",
            ),
            _ => tr("Incluir mi voz", "Include my voice"),
        };
        let include = matches!(voice, State::Heard | State::LeftOut).then(|| {
            let heard = voice == State::Heard;
            Button::new("my-voice")
                .outline()
                .icon(icon(if heard { "mic" } else { "mic-off" }))
                .selected(heard)
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.voice.want(!heard);
                    cx.notify();
                }))
        });
        div()
            .h(px(32.)) // not the skin's to change
            .flex()
            .items_center()
            .gap(px(10.5))
            .child(div().size(px(10.)).rounded_full().bg(cx.theme().danger))
            .child(div().font_weight(FontWeight::MEDIUM).child(what))
            .child(div().text_color(cx.theme().muted_foreground).child(clock(heard)))
            .child(div().flex_1())
            .children(include)
            .child(
                Button::new("stop")
                    .danger()
                    .icon(icon("square"))
                    .label(tr("Detener", "Stop"))
                    .tooltip(keys("⌘R"))
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            )
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = settings::get(cx);
        let (speed, skipping) = (s.speed, s.skip_pauses);
        let duration = self.shared.read().loudness.duration().max(self.entry.duration);
        let playing = self.player.as_ref().is_some_and(|p| p.is_playing());
        let faint = cx.theme().muted_foreground;
        let jump = |id, name, tip, by: f64| {
            icon_button(id, name, tip).on_click(cx.listener(move |this, _, _, cx| this.seek(this.position + by, cx)))
        };
        let above = theme::look(cx).ui.player_position == Place::Top;
        let menu_at = if above { Anchor::TopRight } else { Anchor::BottomRight };
        let document = cx.entity();
        let saved = silence::saved(&self.cuts);
        let pauses = match saved {
            s if skipping && s >= 1.0 => format!("{} −{}", tr("Saltar pausas", "Skip pauses"), clock(s)),
            _ => tr("Saltar pausas", "Skip pauses").into(),
        };
        let playback = self.player.is_some().then(|| {
            div()
                .flex()
                .items_center()
                .gap(theme::space(1.))
                .child(jump("back", "rotate-ccw", tr("10 s atrás", "Back 10 s"), -10.0))
                .child(
                    Button::new("play")
                        .ghost()
                        .icon(icon(if playing { "pause" } else { "play" }))
                        .tooltip(if playing {
                            tr("Pausa  espacio", "Pause  space")
                        } else {
                            tr("Reproducir  espacio", "Play  space")
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))),
                )
                .child(jump("forward", "rotate-cw", tr("10 s adelante", "Forward 10 s"), 10.0))
                .child(
                    div()
                        .ml(theme::space(2.))
                        .text_size(theme::type_size(theme::DETAIL))
                        .child(clock(self.position))
                        .text_color(cx.theme().foreground),
                )
                .child(
                    div()
                        .text_size(theme::type_size(theme::DETAIL))
                        .text_color(faint)
                        .child(format!("/ {}", clock(duration))),
                )
        });
        let working = self.is_running().then(|| {
            let t = self.shared.read();
            let text = match (self.phase, t.progress) {
                (Phase::Busy(what), _) => what.to_owned(),
                (_, Some(p)) => format!("{} {:.0} %", tr("Transcribiendo", "Transcribing"), p * 100.),
                _ => tr("Transcribiendo mientras se reproduce", "Transcribing as it plays").into(),
            };
            div()
                .flex()
                .items_center()
                .gap(theme::space(2.))
                .child(div().text_size(theme::type_size(theme::DETAIL)).text_color(faint).child(text))
                .child(
                    Button::new("cancel")
                        .small()
                        .outline()
                        .label(tr("Detener", "Stop"))
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
        });
        div()
            .h(theme::row(32.))
            .flex()
            .items_center()
            .gap(theme::space(3.))
            .children(playback)
            .child(div().flex_1())
            .children(working)
            .when(self.player.is_some(), |d| {
                d.child(
                    Button::new("pauses")
                        .small()
                        .ghost()
                        .label(pauses)
                        .tooltip(tr(
                            "Acorta los silencios; las palabras no se aceleran",
                            "Shortens silences; words aren't sped up",
                        ))
                        .selected(skipping)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_pauses(cx))),
                )
                .child(
                    Button::new("speed")
                        .small()
                        .ghost()
                        .label(format!("{speed}×"))
                        .tooltip(tr("Velocidad", "Speed"))
                        .dropdown_caret(true)
                        .dropdown_menu_with_anchor(menu_at, move |menu, _, _| {
                            SPEEDS.iter().fold(menu, |menu, &s| {
                                let document = document.clone();
                                choice(menu, format!("{s}×"), s == speed, move |_, cx| {
                                    document.update(cx, |d, cx| d.set_speed(s, cx));
                                })
                            })
                        }),
                )
            })
    }

    /// The whole recording, coloured by speaker, and where playback is. Click or drag to go there. While recording,
    /// the last half minute.
    fn wave(&self, live: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (shared, spans, position) = (self.shared.clone(), self.spans.clone(), self.position);
        let cuts = if settings::get(cx).skip_pauses { self.cuts.clone() } else { Default::default() };
        let style = theme::look(cx).ui.wave;
        let plain = cx.theme().muted_foreground.opacity(0.45);
        let (head, played) = (cx.theme().primary, if live { 1.0 } else { 0.45 });
        let colours = theme::look(cx).speakers.clone();
        let playable = self.player.is_some() && !live;
        let document = cx.entity();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let t = shared.read();
                let end = t.loudness.duration();
                let (from, to) = if live { ((end - 30.0).max(0.0), end.max(30.0)) } else { (0.0, end.max(0.1)) };
                let step = if style == Wave::Solid { px(2.) } else { px(3.) };
                let wide = px(2.);
                let bars = ((bounds.size.width / step) as usize).max(1);
                let mut row = 0;
                let mut tops = vec![];
                for i in 0..bars {
                    let at = |i: usize| from + (to - from) * i as f64 / bars as f64;
                    let (a, b) = (at(i), at(i + 1));
                    if a >= end {
                        break;
                    }
                    while row < spans.len() && spans[row].1 < a {
                        row += 1;
                    }
                    let speaker = spans.get(row).filter(|s| s.0 <= b).map(|s| s.2);
                    let height = (bounds.size.height * t.loudness.peak(a, b)).max(px(2.));
                    let y = bounds.origin.y + (bounds.size.height - height) / 2.;
                    if style == Wave::Line {
                        tops.push((bounds.origin.x + step * i as f32, height, speaker));
                        continue;
                    }
                    let bar = Bounds::new(point(bounds.origin.x + step * i as f32, y), size(wide, height));
                    let colour = speaker.map_or(plain, |s| colours[s % colours.len()]);
                    let colour =
                        if playable && position > 0.0 && a > position { colour.opacity(played) } else { colour };
                    window.paint_quad(fill_quad(bar, colour).corner_radii(if style == Wave::Solid {
                        px(0.)
                    } else {
                        px(1.)
                    }));
                }
                trace(window, bounds, &tops, step, |speaker| speaker.map_or(plain, |s| colours[s % colours.len()]));
                drop(t);
                if !playable {
                    return;
                }
                let x = |t: f64| bounds.origin.x + bounds.size.width * ((t / to).min(1.0)) as f32;
                for (a, b) in cuts.iter() {
                    let mark = point(x(*a), bounds.origin.y + bounds.size.height - px(2.));
                    window.paint_quad(fill_quad(Bounds::new(mark, size(x(*b) - x(*a), px(2.))), plain));
                }
                let line = Bounds::new(point(x(position), bounds.origin.y), size(px(2.), bounds.size.height));
                window.paint_quad(fill_quad(line, head));
                let go = move |position: Point<Pixels>, cx: &mut App| {
                    let part = ((position.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0);
                    document.update(cx, |d, cx| d.seek(f64::from(part) * to, cx));
                };
                let drag = go.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    if phase.bubble() && e.button == MouseButton::Left && bounds.contains(&e.position) {
                        go(e.position, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() && e.pressed_button == Some(MouseButton::Left) && bounds.contains(&e.position) {
                        drag(e.position, cx);
                    }
                });
            },
        )
        .w_full()
        .h(px(WAVE))
    }
}

/// The sound as one line, up by as much as it's loud, in the colour of who speaks.
pub fn trace(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    tops: &[(Pixels, Pixels, Option<usize>)],
    step: Pixels,
    colour: impl Fn(Option<usize>) -> Hsla,
) {
    let mut from = 0;
    while from < tops.len() {
        let speaker = tops[from].2;
        let same = tops[from..].iter().take_while(|t| t.2 == speaker).count();
        // up to where the next one starts, so that there's no gap
        let part = &tops[from..(from + same + 1).min(tops.len())];
        let bottom = bounds.origin.y + bounds.size.height - px(1.);
        let at = |t: &(Pixels, Pixels, Option<usize>)| point(t.0, (bottom - t.1 + px(1.)).min(bottom));
        let mut path = PathBuilder::stroke(px(1.5));
        path.move_to(at(&part[0]));
        match part {
            [only] => path.line_to(at(only) + point(step, px(0.))),
            _ => part[1..].iter().for_each(|t| path.line_to(at(t))),
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, colour(speaker));
        }
        from += same;
    }
}
