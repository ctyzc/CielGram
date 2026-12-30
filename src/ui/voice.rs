//! Голосовое и видеосообщение в строке ввода: запись, отмена, отправка.

use std::time::{Duration, Instant};

use gpui_kit::{assets::IconName, *};

use super::{Cielgram, circle, mac};
use crate::camera::{self, Camera};
use crate::lang::tr;
use crate::model::{Cmd, Voice, fmt_duration};
use crate::theme::{self, c};
use crate::voice::{self, Recorder};

/// Идущая запись: кому она и чем пишется.
pub(super) struct Recording {
    pub chat: i64,
    /// Тема форума, в которой начали запись.
    pub topic: Option<i32>,
    source: Source,
    /// Кнопка микрофона ещё зажата: с какого момента.
    pub held: Option<Instant>,
}

/// Чем пишется: одним микрофоном или вместе с камерой.
enum Source {
    Voice(Recorder),
    Round(Camera),
}

impl Source {
    fn error(&self) -> Option<String> {
        match self {
            Self::Voice(r) => r.error(),
            Self::Round(r) => r.error(),
        }
    }

    fn seconds(&self) -> f32 {
        match self {
            Self::Voice(r) => r.seconds(),
            Self::Round(r) => r.length().as_secs_f32(),
        }
    }

    fn levels(&self) -> Vec<f32> {
        match self {
            Self::Voice(r) => r.levels(40),
            Self::Round(r) => r.levels(),
        }
    }
}

/// Диаметр кружка над полем ввода, пока он пишется.
const LENS: f32 = 300.;

/// Отпустили раньше — это щелчок, запись идёт дальше; позже — отправляем.
const HOLD: Duration = Duration::from_millis(500);

/// Голосовое, которое не ушло: ждёт повтора или удаления.
pub(super) struct Unsent {
    pub chat: i64,
    pub reply_to: Option<i32>,
    pub voice: Voice,
}

impl Cielgram {
    /// `round` — видеосообщение; `held` — кнопку держат, и отпускание отправит запись.
    pub(super) fn start_voice(&mut self, round: bool, held: bool, cx: &mut Context<Self>) {
        let Some(chat) = self.selected.filter(|_| self.voice.is_none()) else { return };
        self.error = None;
        self.emoji_open = false;
        self.stop_circle(cx);
        // В демо-режиме настоящие микрофон и камера не открываются никогда.
        let demo = std::env::var_os("CIEL_DEMO").is_some();
        let source = if round { Source::Round(Camera::start(demo)) } else { Source::Voice(Recorder::start(demo)) };
        let step = Duration::from_millis(if round { 25 } else { 100 });
        self.voice = Some(Recording { chat, topic: self.topic_root(), source, held: held.then(Instant::now) });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(step).await;
                let Ok(true) = this.update(cx, |this, cx| this.voice_tick(cx)) else { break };
            }
        })
        .detach();
        cx.notify();
    }

    /// Обновляет строку записи; `false` — записывать больше нечего.
    fn voice_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(rec) = &self.voice else {
            if let Some(old) = self.lens.take() {
                cx.drop_image(old, None);
            }
            return false;
        };
        if let Source::Round(camera) = &rec.source
            && let Some(image) = camera.take_frame().and_then(|data| image::RgbaImage::from_raw(camera::SIDE, camera::SIDE, data))
            && let Some(old) = self.lens.replace(std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
        {
            cx.drop_image(old, None);
        }
        if let Some(e) = rec.source.error() {
            self.voice = None;
            self.error = Some(tf!("Не удалось записать: {e}", "Could not record: {e}"));
        } else if crate::tray::hidden() {
            // Окно убрали в трей: тайком не записываем.
            self.voice = None;
        }
        cx.notify();
        // Следующий такт после конца записи отпустит кадр камеры.
        self.voice.is_some() || self.lens.is_some()
    }

    pub(super) fn cancel_voice(&mut self, cx: &mut Context<Self>) {
        self.voice = None;
        cx.notify();
    }

    /// Отпустили кнопку мыши после нажатия на микрофон.
    fn release_voice(&mut self, cx: &mut Context<Self>) {
        let held = self.voice.as_mut().and_then(|r| r.held.take());
        if held.is_some_and(|since| since.elapsed() >= HOLD) {
            self.send_voice(cx);
        }
    }

    fn send_voice(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = self.voice.take() else { return };
        let reply_to = self.take_reply();
        let chat = rec.chat;
        let work = cx.background_executor().spawn(async move {
            match rec.source {
                Source::Voice(recorder) => {
                    let (samples, rate) = recorder.finish();
                    voice::save(samples, rate)
                }
                Source::Round(camera) => camera.finish(),
            }
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                match done {
                    Ok(voice) if crate::extras::tweak(|t| t.ask_voice) => {
                        let length = fmt_duration(voice.seconds as i32);
                        let text = if voice.round.is_some() { tf!("Отправить видеосообщение? Длина {length}", "Send the video message? Length {length}") } else { tf!("Отправить голосовое? Длина {length}", "Send the voice message? Length {length}") };
                        this.ask_do(text, tr("Отправить", "Send"), move |this, _, _| this.dispatch(Cmd::SendVoice { chat, voice: voice.clone(), reply_to }), cx);
                    }
                    Ok(voice) => this.dispatch(Cmd::SendVoice { chat, voice, reply_to }),
                    Err(e) => this.error = Some(tf!("Не отправлено: {e}", "Not sent: {e}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Строка вместо поля ввода, пока идёт запись.
    pub(super) fn recording_bar(&self, rec: &Recording, cx: &mut Context<Self>) -> Div {
        let bars = rec.source.levels().into_iter().map(|level| {
            div().w(px(3.)).flex_none().rounded_full().h(px(3. + level.sqrt() * 22.)).bg(c(theme::SUB))
        });
        let lens = matches!(rec.source, Source::Round(_)).then(|| {
            let inner = LENS - 12.;
            let face = div().size(px(inner)).rounded_full().overflow_hidden().bg(c(theme::COMPOSE)).flex().items_center().justify_center();
            let face = match &self.lens {
                Some(frame) => face.child(img(ImageSource::from(frame.clone())).size(px(inner)).rounded_full().object_fit(ObjectFit::Cover)),
                None => face.child(div().text_sm().text_color(c(theme::SUB)).child(tr("Включаю камеру…", "Starting the camera…"))),
            };
            let part = rec.source.seconds() / camera::MAX.as_secs_f32();
            let circle = div().relative().size(px(LENS)).rounded_full().shadow_lg().bg(c(theme::BACKDROP)).flex().items_center().justify_center().child(face).child(circle::ring(part.min(1.), theme::RED));
            div().absolute().left_0().right_0().bottom(px(theme::CAPSULE + 40.)).flex().justify_center().child(circle)
        });
        div()
            .relative()
            .flex_none()
            .px_3()
            .pt_1()
            .pb_2()
            .flex()
            .items_center()
            .gap_2()
            // Отпустить зажатую кнопку можно где угодно: внутри строки или мимо неё.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.release_voice(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.release_voice(cx)))
            .children(lens)
            .child(
                mac::round_button("voice-cancel", IconName::Trash, false)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_voice(cx)))
                    // Зажали микрофон и отпустили на корзине: запись не нужна.
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        if this.voice.as_ref().is_some_and(|r| r.held.is_some()) {
                            cx.stop_propagation();
                            this.cancel_voice(cx);
                        }
                    })),
            )
            .child(
                mac::capsule()
                    .flex_1()
                    .min_w_0()
                    .h(px(44.))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().size(px(10.)).flex_none().rounded_full().bg(c(theme::RED)))
                    .child(div().flex_none().child(fmt_duration(rec.source.seconds() as i32)))
                    .child(div().flex_1().min_w_0().h_full().overflow_hidden().flex().items_center().justify_end().gap(px(2.)).children(bars)),
            )
            .child(mac::round_button("voice-send", IconName::ArrowUp, true).on_click(cx.listener(|this, _, _, cx| this.send_voice(cx))))
    }

    /// Полоска над полем ввода, если голосовое в этот чат не ушло.
    pub(super) fn unsent_voice_strip(&self, chat: i64, cx: &mut Context<Self>) -> Option<Div> {
        let unsent = self.unsent_voice.as_ref().filter(|u| u.chat == chat)?;
        let length = fmt_duration(unsent.voice.seconds as i32);
        let text = if unsent.voice.round.is_some() { tf!("Видеосообщение не отправлено ({length})", "Video message not sent ({length})") } else { tf!("Голосовое не отправлено ({length})", "Voice message not sent ({length})") };
        Some(
            div()
                .mx_3()
                .py_1()
                .flex()
                .items_center()
                .gap_3()
                .text_sm()
                .child(div().flex_1().min_w_0().truncate().text_color(c(theme::SUB)).child(text))
                .child(mac::link("voice-retry", tr("Повторить", "Retry")).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(u) = this.unsent_voice.take() {
                        this.error = None;
                        let _ = this.dispatch(Cmd::SendVoice { chat: u.chat, voice: u.voice, reply_to: u.reply_to });
                    }
                    cx.notify();
                })))
                .child(mac::link("voice-drop", tr("Удалить", "Delete")).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(u) = this.unsent_voice.take() {
                        let _ = std::fs::remove_file(u.voice.path);
                    }
                    cx.notify();
                }))),
        )
    }
}
